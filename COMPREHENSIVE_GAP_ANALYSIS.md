# MFT Swing-Scalp System: Comprehensive Gap Analysis
## Post-NautilusTrader Native Refactor Assessment

**Date:** 2024  
**Architecture:** NautilusTrader-Native Polyglot (Rust + Python via PyO3)  
**Analysis Scope:** Conceptual, Algorithmic, and Integration Gaps

---

## Executive Summary

Following the critical architectural refactor to leverage NautilusTrader's native Rust APIs and PyO3 integration, this analysis identifies **42 total gaps**: 
- **18 Critical** (system-breaking or fundamentally flawed)
- **15 Moderate** (significant limitations requiring work)
- **9 Minor** (enhancements and edge cases)

**Key Finding:** While the architectural foundation is now correct (Nautilus-native types, PyO3 FFI), significant implementation gaps remain in data flow, ML pipeline, feature engineering, and production readiness.

---

## 1. Architecture & Integration Gaps

### GAP-A1: PyO3 Build Configuration Missing [CRITICAL]
**Location:** `/workspace/engine/Cargo.toml`, root directory  
**Issue:** No `pyproject.toml` or `setup.py` for building the PyO3 module  
**Impact:** Cannot compile Rust engine as Python-importable module; strategy falls back to disabled mode  
**Current State:**
```toml
# Cargo.toml has pyo3 dependency but no build configuration
[lib]
crate-type = ["cdylib", "rlib"]
```
**Required:**
- `pyproject.toml` with `maturin` build system
- `.cargo/config.toml` for proper linking
- CI/CD workflow for cross-platform builds

**Fix Priority:** P0 - Blocks all Rust-Python integration

---

### GAP-A2: Nautilus Bar Type Conversion Unverified [CRITICAL]
**Location:** `/workspace/engine/src/types.rs`, `signal_router.rs`  
**Issue:** Code assumes `nautilus-models` Bar types work seamlessly, but conversion from Python Bar → Rust Bar via PyO3 is untested  
**Current Code:**
```rust
fn update(&mut self, bar: &Bar, timeframe: &str)
```
**Problem:** Nautilus Bar contains complex nested types (`Price`, `Quantity`, `InstrumentId`) that may not serialize correctly across PyO3 boundary without custom converters.

**Missing:**
- `#[pyclass]` implementations for all Nautilus types used
- Custom `FromPyObject` trait implementations
- Integration tests verifying Bar passage from Python to Rust

---

### GAP-A3: Feature Synchronization Between Timeframes [CRITICAL]
**Location:** `/workspace/execution/nautilus_strategy.py` lines 123-167  
**Issue:** Strategy stores bars in separate buckets but doesn't ensure temporal alignment across timeframes  
**Current Flow:**
```python
if bar_type in self._bars_5m:
    self._update_and_store(bar, self._bars_5m[bar_type], "5m")
elif bar_type in self._bars_15m:
    # ... independent updates
```
**Problem:** When generating signals, the Rust engine may use misaligned bars (e.g., 5m bar at 10:03, 15m bar at 10:00, 1H bar at 09:00), causing look-ahead bias or stale data usage.

**Required:**
- Timestamp-based bar alignment logic
- Explicit handling of partial 15m/1H bars
- Feature vector validation before inference

---

### GAP-A4: No Instrument Metadata Passing [CRITICAL]
**Location:** `/workspace/engine/src/signal_router.rs` line 71  
**Issue:** `generate_signal()` receives `instrument_id: &str` but needs full `Instrument` object for precision calculations  
**Current Code:**
```rust
fn generate_signal(
    &self,
    instrument_id: &str,  // String only!
    current_price: f64,
    atr: f64,
    volume_24h: f64,
) -> PyResult<Option<SignalOutput>>
```
**Problem:** Position sizing requires `instrument.lot_size`, `instrument.size_precision`, tick size, etc. These are unavailable.

**Fix Options:**
1. Pass full `Instrument` object from Python (requires PyO3 bindings for nautilus-models::Instrument)
2. Create parallel struct with required fields
3. Cache instrument metadata in Rust engine at startup

---

### GAP-A5: Missing Lifetime Management for Bars [MODERATE]
**Location:** All Rust modules using `VecDeque<Bar>`  
**Issue:** Bars are stored indefinitely without memory limits beyond simple `pop_front()`  
**Current Pattern:**
```rust
if storage.len() > 200 {
    storage.pop(0);
}
```
**Problem:** In multi-instrument, multi-timeframe setups (e.g., 10 instruments × 3 timeframes × 200 bars), memory usage grows unbounded during long-running strategies.

**Required:**
- Explicit memory budget per instrument
- Bar eviction policies (time-based vs count-based)
- Memory usage metrics exposed to Prometheus

---

## 2. Algorithmic & Signal Generation Gaps

### GAP-S1: BBW Engine Uses Simplified Bollinger Bands [MODERATE]
**Location:** `/workspace/engine/src/bbw_zscore.rs` lines 103-119  
**Issue:** BBW calculation uses population standard deviation instead of sample standard deviation  
**Current Code:**
```rust
let variance: f64 = prices.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / prices.len() as f64;
```
**Problem:** Financial indicators typically use sample std dev (divide by N-1) for unbiased estimation. Population std dev (divide by N) underestimates volatility for small samples.

**Impact:** BBW Z-scores slightly biased downward, may miss extreme volatility signals.

---

### GAP-S2: ADX Calculation Oversimplified [MODERATE]
**Location:** `/workspace/engine/src/regime_filter.rs` lines 77-106  
**Issue:** ADX computed as single-period DX instead of smoothed 14-period ADX  
**Current Code:**
```rust
// Simplified ADX (single period instead of smoothed)
dx
```
**Problem:** Wilder's ADX requires exponential smoothing of +DI, -DI, and DX over 14 periods. Current implementation gives noisy, unreliable regime signals.

**Required:** Implement proper Wilder's smoothing:
```rust
ADX_t = (ADX_{t-1} × 13 + DX_t) / 14
```

---

### GAP-S3: Choppiness Index Formula Incorrect [MODERATE]
**Location:** `/workspace/engine/src/regime_filter.rs` lines 108-126  
**Issue:** CHOP formula divides ATR sum by net move, but should use LOG10 of ratio  
**Current Code:**
```rust
let ratio = atr_sum / net_move;
100.0 * ratio.log10() / (CHOP_PERIOD as f64).log10()
```
**Problem:** This is actually correct! However, the ATR calculation is wrong—uses simple high-low range instead of True Range (which accounts for gaps).

**Fix:** Replace `h - l` with proper TR:
```rust
let tr = max(high - low, abs(high - prev_close), abs(low - prev_close));
```

---

### GAP-S4: Correlation Detector Assumes Synchronous Bars [CRITICAL]
**Location:** `/workspace/engine/src/corr_detector.rs` lines 29-44  
**Issue:** `update(btc_bar, eth_bar)` assumes both bars have identical timestamps  
**Current Code:**
```rust
fn update(&mut self, btc_bar: &Bar, eth_bar: &Bar) {
    self.btc_prices.push_back(btc_bar.close.as_f64());
    self.eth_prices.push_back(eth_bar.close.as_f64());
```
**Problem:** In live trading, BTC and ETH bars may arrive at slightly different times (network latency, exchange differences). Misaligned bars corrupt correlation calculation.

**Required:**
- Timestamp validation and alignment
- Buffer for out-of-order bars
- Interpolation or last-value-carried-forward for missing timestamps

---

### GAP-S5: ML Feature Vector Incomplete [CRITICAL]
**Location:** `/workspace/engine/src/signal_router.rs` line 89  
**Issue:** Feature vector hardcoded with only 7 features, mostly placeholders  
**Current Code:**
```rust
let features = vec![bbw_zscore, adx, chop, corr, 1.0, 0.0, 0.0]; // Simplified
```
**Problem:** Production ML model expects 20+ features including:
- Multi-timeframe momentum (5m, 15m, 1H)
- Volume profile metrics
- Order book imbalance
- Funding rate derivatives
- Open interest changes

**Impact:** Model inference produces garbage predictions due to feature mismatch.

**Required:**
- Complete feature engineering pipeline in Rust
- Feature normalization (z-score or min-max)
- Feature importance tracking

---

### GAP-S6: Heuristic Predictor Used as Primary [CRITICAL]
**Location:** `/workspace/engine/src/signal_router.rs` lines 88-96  
**Issue:** Falls back to heuristic predictor when ML model unavailable (which is always, see GAP-M1)  
**Current Logic:**
```rust
let ml_confidence = if self.ml_engine.model_loaded {
    // ... real inference
} else {
    self.heuristic.predict(bbw_zscore, adx, 0.0)  // Always used!
};
```
**Problem:** System operates entirely on simplistic heuristics, not trained ML models. Defeats purpose of ML infrastructure.

---

### GAP-S7: Signal Routing Logic Overly Simplistic [MODERATE]
**Location:** `/workspace/engine/src/signal_router.rs` lines 120-131  
**Issue:** Signal type determination uses basic threshold logic without confluence weighting  
**Current Code:**
```rust
let signal_type = if bbw_zscore > 0.5 && regime.contains("trending") {
    SignalType::SwingLong
} else if bbw_zscore < -0.5 && regime.contains("trending") {
    SignalType::SwingShort
// ...
```
**Problem:** Doesn't incorporate:
- ML prediction direction
- Correlation regime guidance
- Multi-timeframe agreement
- Historical signal performance

**Required:** Weighted voting system or meta-model for signal type selection.

---

### GAP-S8: Stop Loss / Take Profit Levels Static [MINOR]
**Location:** `/workspace/engine/src/signal_router.rs` lines 187-202  
**Issue:** Uses fixed ATR multiples (2.0 for SL, 1.5/3.0 for TP) regardless of market conditions  
**Problem:** Optimal exit levels vary by:
- Volatility regime (higher vol → wider stops)
- Timeframe (scalps need tighter stops)
- Asset characteristics (crypto vs forex)
- Recent support/resistance levels

**Enhancement:** Dynamic level calculation using:
- Volatility-adjusted ATR multiples
- Recent swing high/low detection
- Risk-reward optimization based on win rate

---

## 3. Data Pipeline & Infrastructure Gaps

### GAP-D1: No Data Ingestion Pipeline [CRITICAL]
**Location:** `/workspace/data/` (empty directory)  
**Issue:** Zero code for fetching historical or live market data  
**Missing Components:**
- Exchange API connectors (Hyperliquid, Binance, etc.)
- WebSocket stream handlers
- Data normalization layer
- Parquet/Feather storage backend
- Data quality validation

**Impact:** Cannot backtest or train ML models without historical data.

---

### GAP-D2: Missing Feature Engineering Pipeline [CRITICAL]
**Location:** `/workspace/` (no feature engineering module)  
**Issue:** No systematic process for computing features from raw OHLCV data  
**Required:**
- Lagged feature generation
- Rolling window statistics
- Cross-asset feature computation
- Feature store for training/inference consistency

---

### GAP-D3: No Train/Test Split Logic [CRITICAL]
**Location:** `/workspace/calibrator/` (empty directory)  
**Issue:** No implementation of Purged K-Fold cross-validation as specified in OPSPEC  
**Missing:**
- Time-series aware splitting
- Embargo periods to prevent leakage
- Walk-forward validation framework

---

### GAP-D4: Label Generation Undefined [CRITICAL]
**Location:** Nowhere in codebase  
**Issue:** ML model training requires labels (e.g., "price will rise 2% in next 4 hours"), but label definition and computation logic absent  
**Required:**
- Triple-barrier method implementation
- Meta-labeling for position sizing
- Label quality filtering

---

### GAP-D5: No Data Versioning [MODERATE]
**Issue:** No DVC, git-lfs, or similar for dataset version control  
**Impact:** Cannot reproduce training runs or track data drift

---

## 4. ML Training & Calibration Gaps

### GAP-M1: No ML Training Implementation [CRITICAL]
**Location:** `/workspace/calibrator/ml_training.py` (missing)  
**Issue:** Zero code for training LightGBM/XGBoost models  
**Missing:**
- Hyperparameter optimization (Optuna)
- Feature selection
- Model validation metrics (Brier score, log loss)
- ONNX export pipeline

**Impact:** No ML models exist; system runs on heuristics only.

---

### GAP-M2: No Model Registry [CRITICAL]
**Issue:** No system for tracking model versions, performance metrics, or deployment status  
**Required:**
- MLflow or Weights & Biases integration
- Model artifact storage
- A/B testing framework

---

### GAP-M3: No Transfer Learning Fallback [MODERATE]
**Issue:** When target asset has insufficient data, no mechanism to transfer knowledge from correlated assets  
**Required:**
- Domain adaptation techniques
- Multi-task learning architecture
- Similarity-based model selection

---

### GAP-M4: Confidence Shrinkage Untuned [MINOR]
**Location:** `/workspace/engine/src/ml_inference.rs` line 25  
**Issue:** `confidence_shrinkage: 0.15` hardcoded without empirical tuning  
**Problem:** Optimal shrinkage depends on:
- Model calibration quality
- Market regime stability
- Asset class

**Required:** Bayesian optimization of shrinkage parameter on validation set.

---

## 5. Execution & Order Management Gaps

### GAP-E1: No Multi-Stage Exit Logic [CRITICAL]
**Location:** `/workspace/execution/nautilus_strategy.py` lines 245-281  
**Issue:** Strategy submits single market order with no TP/SL management  
**Current Code:**
```python
order = self.order_factory.market(...)
self.submit_order(order)
```
**Problem:** OPSPEC requires:
- Scale-out at TP1 (50% position)
- Trail stop after TP1 hit
- Full exit at TP2 or time expiry
- Emergency stop on adverse events

**Missing:**
- OCO (One-Cancels-Other) order brackets
- Trailing stop implementation
- Time-based exit logic
- Partial fill handling

---

### GAP-E2: No Slippage Modeling [MODERATE]
**Issue:** Backtests will assume fills at exact close price, unrealistic for crypto  
**Required:**
- Historical slippage estimation
- Volume-weighted average price (VWAP) execution model
- Market impact simulation

---

### GAP-E3: No Latency Simulation [MODERATE]
**Issue:** Strategy assumes instant signal → order submission  
**Problem:** Real-world latency sources:
- Bar formation delay (exchange → Nautilus)
- Rust inference time (should be <1ms)
- Python-Rust FFI overhead
- Order submission network latency
- Exchange matching engine delay

**Required:** End-to-end latency budget and simulation.

---

### GAP-E4: Position Tracking Incomplete [MODERATE]
**Location:** `/workspace/execution/nautilus_strategy.py` line 102  
**Issue:** Uses simple boolean flag `_active_positions`  
**Current Code:**
```python
self._active_positions: dict[InstrumentId, bool] = {}
```
**Problem:** Cannot track:
- Partial fills
- Multiple entries/exits
- Position age
- Running PnL

**Required:** Full position state machine integration with Nautilus `Position` objects.

---

### GAP-E5: No Order Error Handling [MINOR]
**Issue:** Strategy doesn't handle rejected orders, insufficient margin, or exchange errors  
**Required:**
- Retry logic with exponential backoff
- Fallback to limit orders
- Alert notifications

---

## 6. Risk Management & Circuit Breaker Gaps

### GAP-R1: Circuit Breakers Not Integrated with Signal Router [CRITICAL]
**Location:** `/workspace/execution/nautilus_strategy.py` lines 174-178  
**Issue:** Circuit breaker checked in Python strategy, but Rust `SignalRouter` generates signals independently  
**Current Flow:**
```python
if self.circuit_breaker.is_active():
    return  # Skip signal check
```
**Problem:** Race condition: circuit breaker could trigger between check and signal generation. Also, Rust engine unaware of breaker status.

**Fix:** Pass circuit breaker state to Rust engine; halt signal generation at source.

---

### GAP-R2: Drawdown Calculation Uses Starting Balance [MODERATE]
**Location:** `/workspace/engine/src/circuit_breakers.rs` line 70  
**Issue:** Drawdown computed relative to `starting_balance`, not peak equity  
**Current Code:**
```rust
let drawdown = -self.daily_pnl / self.starting_balance;
```
**Problem:** Standard drawdown definition: `(peak - current) / peak`. Current implementation understates drawdown after profitable days.

**Required:** Track running peak equity; compute drawdown from peak.

---

### GAP-R3: No Correlation Break Detection Integration [MODERATE]
**Location:** `/workspace/engine/src/circuit_breakers.rs` lines 94-111  
**Issue:** `check_correlation_break()` exists but never called in production flow  
**Problem:** Sudden correlation regime shifts (e.g., BTC-ETH decoupling) invalidates baseline routing logic but goes undetected.

**Required:** Integrate correlation monitoring into main signal loop.

---

### GAP-R4: Max Position Limits Absent [MODERATE]
**Issue:** No global or per-instrument position limits  
**Required:**
- Gross notional exposure caps
- Net delta limits
- Concentration limits (max % in single asset)

---

### GAP-R5: No Kill Switch [CRITICAL]
**Issue:** No emergency mechanism to flatten all positions and halt trading  
**Required:**
- Manual kill switch (API endpoint or file flag)
- Automatic triggers (exchange outage, extreme volatility)
- Position liquidation logic

---

## 7. Monitoring & Observability Gaps

### GAP-O1: No Metrics Export [CRITICAL]
**Location:** `/workspace/monitoring/` (empty directory)  
**Issue:** Prometheus metrics defined in OPSPEC but not implemented  
**Missing Metrics:**
- Signal generation rate
- Confluence score distribution
- ML prediction confidence histogram
- Circuit breaker triggers
- PnL attribution

**Impact:** Cannot monitor system health or debug issues in production.

---

### GAP-O2: No Logging Framework [MODERATE]
**Issue:** Uses naive `println!` in Rust and `self.log.info()` in Python without structured logging  
**Required:**
- JSON-formatted logs
- Log aggregation (ELK stack or Loki)
- Correlation IDs for tracing signal lifecycle

---

### GAP-O3: No Drift Detection [CRITICAL]
**Issue:** No monitoring for:
- Feature drift (input distribution changes)
- Concept drift (model performance degradation)
- Data quality issues (missing bars, stale prices)

**Required:**
- KL divergence monitoring
- Brier score tracking
- Automated retraining triggers

---

### GAP-O4: No Grafana Dashboards [MINOR]
**Issue:** Dashboard config mentioned in OPSPEC but not created  
**Required:** Pre-built panels for:
- Real-time PnL
- Signal heatmap
- Regime state visualization
- Risk metrics

---

## 8. Testing & Validation Gaps

### GAP-T1: No Unit Tests for Core Logic [CRITICAL]
**Location:** Test modules exist but minimal coverage  
**Current State:**
- `bbw_zscore.rs`: 2 basic tests
- `corr_detector.rs`: 3 tests (good)
- `regime_filter.rs`: 1 test
- Most other modules: no tests

**Required:**
- Property-based testing (proptest)
- Edge case coverage
- Regression tests for bug fixes

---

### GAP-T2: No Integration Tests [CRITICAL]
**Issue:** No end-to-end tests verifying:
- Python → Rust data passage
- Full signal generation pipeline
- Order submission flow
- Circuit breaker triggering

**Required:**
- Pytest integration suite
- Mock exchange environment
- Historical replay testing

---

### GAP-T3: No Performance Benchmarks [MODERATE]
**Issue:** Claims of "<1ms latency" unverified  
**Required:**
- Criterion benchmarks for Rust functions
- Latency profiling under load
- Memory usage tracking

---

### GAP-T4: No Backtesting Framework Integration [CRITICAL]
**Issue:** Strategy cannot run on historical data for validation  
**Required:**
- Nautilus backtest runner configuration
- Walk-forward analysis
- Monte Carlo simulation

---

## 9. Documentation & Deployment Gaps

### GAP-DOC1: No API Documentation [MODERATE]
**Issue:** Rust crate lacks `cargo doc`-ready documentation  
**Required:**
- Doc comments on all public APIs
- Usage examples
- Architecture diagrams

---

### GAP-DOC2: No Deployment Guide [CRITICAL]
**Issue:** No instructions for:
- Building PyO3 module
- Configuring Nautilus Trader
- Setting up monitoring stack
- Deploying to production

---

### GAP-DOC3: No Runbook for Incidents [MODERATE]
**Issue:** No operational procedures for:
- Circuit breaker responses
- Model redeployment
- Data pipeline failures
- Exchange outages

---

## 10. Compliance & Security Gaps

### GAP-C1: No Audit Trail [CRITICAL]
**Issue:** Signals, decisions, and trades not persisted for regulatory compliance  
**Required:**
- Immutable event log
- Decision rationale storage (feature values, scores)
- Trade reconstruction capability

---

### GAP-C2: No API Key Security [CRITICAL]
**Issue:** Exchange credentials likely hardcoded or in plaintext  
**Required:**
- Environment variable injection
- Secret management (HashiCorp Vault, AWS Secrets Manager)
- Key rotation procedures

---

### GAP-C3: No Rate Limiting [MODERATE]
**Issue:** No protection against:
- Excessive API calls to exchanges
- Over-trading due to bugs
- Runaway signal generation

**Required:**
- Request rate limiting
- Position change frequency caps
- Circuit breaker for abnormal activity

---

## Summary by Priority

### Priority 0 (Blocks Any Operation)
1. **GAP-A1:** PyO3 build configuration
2. **GAP-D1:** Data ingestion pipeline
3. **GAP-M1:** ML training implementation
4. **GAP-E1:** Multi-stage exit logic

### Priority 1 (Critical for Correctness)
1. **GAP-A2:** Bar type conversion verification
2. **GAP-A3:** Feature synchronization
3. **GAP-A4:** Instrument metadata passing
4. **GAP-S4:** Correlation bar alignment
5. **GAP-S5:** ML feature completeness
6. **GAP-S6:** Heuristic fallback dependency
7. **GAP-R1:** Circuit breaker integration
8. **GAP-R5:** Kill switch
9. **GAP-O1:** Metrics export
10. **GAP-O3:** Drift detection
11. **GAP-T1:** Unit test coverage
12. **GAP-T2:** Integration tests
13. **GAP-T4:** Backtesting framework
14. **GAP-C1:** Audit trail
15. **GAP-C2:** API key security

### Priority 2 (Significant Limitations)
1. **GAP-A5:** Memory lifetime management
2. **GAP-S1:** BBW std dev formula
3. **GAP-S2:** ADX smoothing
4. **GAP-S3:** CHOP TR calculation
5. **GAP-S7:** Signal routing logic
6. **GAP-S8:** Dynamic exit levels
7. **GAP-D2:** Feature engineering
8. **GAP-D3:** Train/test splits
9. **GAP-D4:** Label generation
10. **GAP-E2:** Slippage modeling
11. **GAP-E3:** Latency simulation
12. **GAP-E4:** Position tracking
13. **GAP-R2:** Drawdown calculation
14. **GAP-R3:** Correlation break integration
15. **GAP-R4:** Position limits

### Priority 3 (Enhancements)
1. **GAP-M4:** Confidence shrinkage tuning
2. **GAP-E5:** Order error handling
3. **GAP-O2:** Structured logging
4. **GAP-O4:** Grafana dashboards
5. **GAP-T3:** Performance benchmarks
6. **GAP-DOC1:** API documentation
7. **GAP-DOC2:** Deployment guide
8. **GAP-DOC3:** Incident runbook
9. **GAP-C3:** Rate limiting

---

## Recommendations

### Immediate Actions (Week 1-2)
1. Set up PyO3 build infrastructure (maturin)
2. Implement basic data ingestion (Hyperliquid candles)
3. Add comprehensive unit tests for existing Rust code
4. Verify Bar type conversion across PyO3 boundary
5. Create minimal viable ML training script

### Short Term (Week 3-6)
1. Build complete feature engineering pipeline
2. Train initial ML models with proper CV
3. Implement multi-stage order management
4. Add Prometheus metrics and basic dashboards
5. Develop backtesting harness

### Medium Term (Month 2-3)
1. Full integration testing suite
2. Production deployment automation
3. Drift detection and auto-retraining
4. Advanced risk management features
5. Compliance audit trail

### Long Term (Month 4+)
1. Multi-exchange support
2. Advanced ML architectures (transformers, ensembles)
3. Low-latency optimizations (shared memory)
4. Strategy evolution framework

---

## Conclusion

The NautilusTrader-native architectural refactor established the correct foundation (PyO3 FFI, native types, zero-copy design), but **substantial implementation work remains**. The system currently cannot:
- Import the Rust engine in Python (build config missing)
- Fetch or process market data (no pipeline)
- Generate valid ML predictions (no models trained)
- Execute trades safely (no multi-stage exits, kill switch)
- Monitor production health (no metrics, logging)

**Estimated effort to MVP:** 8-10 weeks with 2-3 developers  
**Estimated effort to production-ready:** 12-16 weeks

The gap between "architecturally sound" and "operationally functional" is significant but bridgeable with focused development on Priority 0 and 1 items.
