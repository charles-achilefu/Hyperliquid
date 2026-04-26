# MFT Swing-Scalp System: Comprehensive Gap Analysis

## Executive Summary

This document provides a detailed conceptual and algorithmic gap analysis of the MFT Swing-Scalp System implementation against the development specification (OPSPEC HYPERLIQUID .txt). The analysis identifies **critical gaps**, **moderate issues**, and **minor improvements** across all system components.

**Total Gaps Identified**: 38 (15 Critical, 14 Moderate, 9 Minor)

---

## 1. DATA LAYER GAPS

### 1.1 Critical Gaps

#### GAP-D1: Missing `validate_mft_data.py` Module
**Spec Reference**: Section "Data Pipeline (`data/`)" - `validate_mft_data.py`  
**Current State**: Validation logic is embedded in `backfill_hyperliquid.py::validate_data()` as a method, not a standalone module.  
**Impact**: 
- Cannot be run independently for data quality audits
- No integration with continuous validation pipeline
- Missing comprehensive sanity checks specified in spec

#### GAP-D2: Missing `feature_engineering.py` Module
**Spec Reference**: Section "Data Pipeline" - `feature_engineering.py`  
**Current State**: Feature computation is scattered across `backfill_hyperliquid.py` and `calibrator/ml_training.py`.  
**Impact**:
- Inconsistent feature computation between training and inference
- No centralized lag rule enforcement
- Duplication of BBW/ADX logic between Python and Rust

#### GAP-D3: Missing `universe_screener.py` Module
**Spec Reference**: Section "Data Pipeline" - `universe_screener.py`  
**Current State**: Not implemented at all.  
**Impact**:
- No live asset discovery mechanism
- No approval tracking for new assets
- Cannot expand beyond manually configured symbols

### 1.2 Moderate Gaps

#### GAP-D4: Incomplete Trade History Fetching
**File**: `data/backfill_hyperliquid.py::fetch_trades()` (lines 97-133)  
**Issue**: Only fetches recent trades, ignores start_date/end_date parameters.  
**Impact**: CVD calculation uses incomplete data; historical backtests have inaccurate flow features.

#### GAP-D5: Missing Open Interest Integration
**File**: `data/backfill_hyperliquid.py` (line 286)  
**Issue**: OI hardcoded to 0.0 instead of fetching from `/info` → `assetCtxs` or GraphQL.  
**Impact**: Missing OI-based features for ML model.

#### GAP-D6: Missing Liquidations Data
**File**: `data/backfill_hyperliquid.py` (line 285)  
**Issue**: Hardcoded to 0 instead of fetching liquidation events.  
**Impact**: Cannot detect liquidation cascades.

### 1.3 Minor Gaps

#### GAP-D7: Backfill Performance Not Validated
**Spec Target**: "< 2 hours for 6mo"  
**Current State**: No benchmarking or performance validation.

#### GAP-D8: No Data Continuity Repair Mechanism
**Current State**: Only warns about continuity issues, doesn't repair gaps.

---

## 2. CALIBRATION LAYER GAPS

### 2.1 Critical Gaps

#### GAP-C1: Missing Rust Backtester (`backtester.rs`)
**Spec Reference**: Section "Calibration Engine" - `backtester.rs`  
**Current State**: Not implemented. Training is Python-only.  
**Impact**: No SIMD-optimized walk-forward evaluation.

#### GAP-C2: Missing `pareto.rs` Module
**Spec Reference**: Section "Calibration Engine" - `pareto.rs`  
**Current State**: Not implemented.  
**Impact**: No multi-objective parameter selection (Sharpe/PF/DD).

#### GAP-C3: Missing `transfer_fallback.py` Module
**Spec Reference**: Section "Calibration Engine" - `transfer_fallback.py`  
**Current State**: Not implemented.  
**Impact**: No cold-start capability for new assets; violates core edge requirement.

### 2.2 Moderate Gaps

#### GAP-C4: PurgedKFold Implementation Issues
**File**: `calibrator/ml_training.py::purged_kfold_split()` (lines 156-188)  
**Issues**:
1. Test split based on sample index, not time
2. Embargo calculated as percentage of samples, not time-based
**Impact**: Data leakage between train/test sets; overfitting risk.

#### GAP-C5: No Walk-Forward Optimization
**File**: `calibrator/ml_training.py` (lines 202-206)  
**Issue**: Only uses first fold: `train_idx, val_idx = splits[0]`  
**Impact**: No robustness testing across multiple periods.

#### GAP-C6: Missing Hyperparameter Grid Search
**File**: `calibrator/ml_training.py` (lines 209-220)  
**Issue**: Uses fixed default LightGBM parameters only.  
**Impact**: Suboptimal model performance.

### 2.3 Minor Gaps

#### GAP-C7: ONNX Export May Fail Silently
**File**: `calibrator/ml_training.py` (lines 289-294)  
**Issue**: Falls back to JSON without raising exception.

#### GAP-C8: No Model Versioning
**Current State**: Models overwrite previous versions.

---

## 3. SIGNAL ENGINE (RUST) GAPS

### 3.1 Critical Gaps

#### GAP-S1: BBW Z-Score Multi-Timeframe Logic Broken ⚠️ MOST CRITICAL
**File**: `engine/src/bbw_zscore.rs` (lines 115-122)  
**Issue**: Bollinger Bands computed on single bar `[bar.close]` instead of price series. No mechanism to aggregate 5m bars into 15m/1H.  
**Impact**: 
- 15m and 1H Z-scores are meaningless
- MTF alignment detection is broken
- **Core edge non-functional**

**Code Evidence**:
```rust
pub fn update(&mut self, bar: &OHLCV, timeframe: Timeframe) -> Option<BbwZscoreResult> {
    let bb = Self::compute_bollinger_bands(&[bar.close])?;  // BUG: Single bar!
```

#### GAP-S2: Missing Edge Amplifiers
**Spec Reference**: "Edge amplifiers: ADX/Chop, sweeps, lead-lag, flow"  
**Current State**: Only ADX/Choppiness implemented.  
**Missing**: Liquidity sweep detection, lead-lag ROC, CVD flow analysis.

#### GAP-S3: ML Inference Does Not Use ONNX Runtime ⚠️ CRITICAL
**File**: `engine/src/ml_inference.rs` (lines 92-102)  
**Issue**: `run_inference()` is a placeholder simulation using logistic function.  
**Impact**: No actual ML predictions; confidence values fabricated.

**Code Evidence**:
```rust
fn run_inference(&self, features: &[f32]) -> Result<f32, String> {
    // Placeholder: simple logistic function simulation
    let sum: f32 = features.iter().sum();
    let probability = 1.0 / (1.0 + (-sum).exp());
    Ok(probability)
}
```

#### GAP-S4: Missing Binary Executables
**File**: `engine/Cargo.toml` references `src/bin/calibrator.rs` and `src/bin/signal_runner.rs`  
**Current State**: `src/bin/` directory does not exist.

### 3.2 Moderate Gaps

#### GAP-S5: Correlation Detector Return Calculation Bug ⚠️ CRITICAL
**File**: `engine/src/corr_detector.rs` (lines 68-88)  
**Issue**: Computes return of returns instead of price returns. Gets last RETURN value and treats it as price.

**Code Evidence**:
```rust
let prev_a = *self.returns_a.back().unwrap_or(&0.0);  // Gets last RETURN, not price!
// ...
let ret_a = (price_a / prev_a - 1.0) * 100.0;  // Computes return OF return!
```

**Impact**: Correlation calculations garbage after first bar.

#### GAP-S6: Position Sizing Kelly Formula Edge Case
**File**: `engine/src/position_sizing.rs` (lines 81-93)  
**Issue**: Kelly formula can produce negative sizes, clamped to 0.

#### GAP-S7: Signal Router Confidence Combination Logic
**File**: `engine/src/signal_router.rs` (lines 186-190)  
**Issue**: High ML confidence adds to LONG score regardless of predicted direction.

### 3.3 Minor Gaps

#### GAP-S8: Missing Circuit Breaker Auto-Resume
**File**: `engine/src/circuit_breakers.rs` (lines 205-220)  
**Issue**: Only LossStreak has auto-resume; others require manual intervention.

#### GAP-S9: No Logging Implementation
**Current State**: Uses `log::warn!()` macros but no logger initialized.

---

## 4. EXECUTION LAYER GAPS

### 4.1 Critical Gaps

#### GAP-E1: Missing Atomic Config Swapper
**Spec Reference**: Section "Execution Bridge" - `config_swapper.py`  
**Current State**: Not implemented.  
**Impact**: No Redis-backed config updates; cannot swap models without restart.

#### GAP-E2: Missing Exit Manager Module
**Spec Reference**: Section "Execution Bridge" - `exit_manager.rs`  
**Current State**: Exit logic embedded in Nautilus strategy, not modular.

#### GAP-E3: Nautilus Strategy Does Not Call Rust Engine ⚠️ CRITICAL
**File**: `execution/nautilus_strategy.py` (lines 131-198)  
**Issue**: `_process_signal()` uses pure Python fallback, never calls Rust.  
**Impact**: Rust signal engine is dead code; core architecture non-functional.

**Code Evidence**:
```python
def _process_signal(self, rust_input: Dict, bar: Bar) -> Dict:
    # Python fallback implementation
    bbw_z = rust_input.get("bbw_z_5m", 0.0)
    # ... simple rule-based logic (NOT calling Rust!)
```

### 4.2 Moderate Gaps

#### GAP-E4: Missing Native Hyperliquid Adapter Configuration
**Current State**: Creates generic LiveConfig, not Hyperliquid-specific.

#### GAP-E5: Multi-Stage Exit Logic Incomplete
**File**: `execution/nautilus_strategy.py::on_bar_update()` (lines 249-275)  
**Missing**: BBW Z decay check for TP2, 21 EMA trailing stop, time stop (90 minutes).

### 4.3 Minor Gaps

#### GAP-E6: No Order Type Selection Logic
**File**: `execution/nautilus_strategy.py` (line 224)  
**Issue**: Always uses market orders; spec requires Limit/TWAP/Market selection.

---

## 5. MONITORING LAYER GAPS

### 5.1 Critical Gaps

#### GAP-M1: Missing KL Monitor Rust Implementation
**Spec Reference**: Section "Monitoring & Governance" - `kl_monitor.rs`  
**Current State**: Only Python implementation exists.  
**Impact**: No real-time drift detection in signal engine.

#### GAP-M2: Metrics Not Integrated with Trading Loop
**File**: `monitoring/metrics.py`  
**Issue**: Standalone module, not called by strategy or engine.

### 5.2 Moderate Gaps

#### GAP-M3: Retrain Scheduler Not Automated
**Current State**: Manual check only; no cron/systemd integration.

#### GAP-M4: No Alert Notification System
**Current State**: Only logs warnings; no PagerDuty/Slack/email.

### 5.3 Minor Gaps

#### GAP-M5: Grafana Dashboard Config Not Deployable
**Issue**: Returns Python dict, not JSON provisioning file.

---

## 6. ARCHITECTURAL GAPS

### 6.1 Critical Gaps

#### GAP-A1: No Inter-Process Communication (IPC) Mechanism ⚠️ BLOCKING
**Spec Architecture**: Shows Rust engine ↔ Python orchestration  
**Current State**: No IPC implemented.  
**Impact**: Rust and Python cannot communicate; entire architecture is siloed.

**Options**:
1. FFI Binding (pyo3)
2. Message Queue (Redis pub/sub, ZeroMQ)
3. HTTP/gRPC service
4. Shared memory

#### GAP-A2: Missing Redis Integration
**Spec References**: "Redis (config)", "Atomic config swapper (Redis-backed)"  
**Current State**: Redis dependency in Cargo.toml but never used.

#### GAP-A3: No Error Handling Strategy
**Issues**: Inconsistent Option/Result usage; no retry logic; no circuit breaker for APIs.

### 6.2 Moderate Gaps

#### GAP-A4: Missing Observability Infrastructure
**Missing**: Prometheus server config, Alertmanager rules, Grafana provisioning, log aggregation.

#### GAP-A5: No Configuration Management
**File**: `config/calibrated/` directory empty, no loading logic.

---

## 7. SPECIFICATION COMPLIANCE SUMMARY

### 7.1 Core Edge Compliance

| Core Edge | Spec Status | Implementation Status | Severity |
|-----------|-------------|----------------------|----------|
| Volatility regime detection via BBW Z-Score MTF | ✅ | ⚠️ Broken (GAP-S1) | **CRITICAL** |
| Signal filtering via LightGBM → ONNX | ✅ | ⚠️ Fake (GAP-S3) | **CRITICAL** |
| Dynamic baseline routing via correlation detector | ✅ | ⚠️ Buggy (GAP-S5) | **CRITICAL** |
| Asset discovery via live universe screener | ✅ | ❌ Missing (GAP-D3) | **CRITICAL** |
| Cold-start capability via transfer-learning | ✅ | ❌ Missing (GAP-C3) | **CRITICAL** |
| Production robustness via Brier/KL monitoring | ✅ | ⚠️ Partial | MODERATE |

### 7.2 Development Roadmap Progress

| Phase | Tasks | Complete | Blocked By |
|-------|-------|----------|------------|
| Phase 1: Foundation | 5 | ~60% | GAP-S1, S3, E3 |
| Phase 2: Edge Amplifiers | 5 | ~20% | GAP-S2 |
| Phase 3: ML & Calibration | 5 | ~40% | GAP-C1, C2, C3 |
| Phase 4: Production Hardening | 5 | ~20% | GAP-A1, A2, E1 |
| Phase 5: Multi-Venue | 5 | 0% | Not started |

### 7.3 Success Criteria Feasibility

| Metric | Target | Current State | Feasible? |
|--------|--------|---------------|-----------|
| Backfill Time | < 2 hours | Not benchmarked | Unknown |
| Signal Latency | < 2ms/bar | N/A (no IPC) | ❌ Not measurable |
| ML Inference | < 50µs | Fake inference | ❌ Not implemented |
| Paper Win Rate | > 48% | No live trading | ❌ Not testable |
| Profit Factor | > 1.8 | No live trading | ❌ Not testable |
| Config Swap Time | < 500ms | Not implemented | ❌ Missing |
| Drift Detection | < 1 minute | Python-only | ⚠️ Partial |

---

## 8. RECOMMENDED REMEDIATION PRIORITY

### Priority 1: Critical Path (Week 1-2) - MUST FIX FOR MVP
1. **Fix BBW Z-Score MTF** (GAP-S1) - Core algorithm broken
2. **Implement ONNX Inference** (GAP-S3) - Replace fake ML
3. **Fix Correlation Detector** (GAP-S5) - Correct return calculation
4. **Add IPC Mechanism** (GAP-A1) - Connect Rust/Python
5. **Create Missing Modules**: feature_engineering.py, universe_screener.py, transfer_fallback.py

### Priority 2: High Impact (Week 3-4)
1. Build Rust Backtester (GAP-C1)
2. Implement Atomic Config Swapper (GAP-E1)
3. Add Edge Amplifiers (GAP-S2)
4. Integrate Monitoring (GAP-M2)
5. Fix PurgedKFold (GAP-C4)

### Priority 3: Medium Impact (Week 5-6)
1. Add KL Monitor to Rust (GAP-M1)
2. Implement Walk-Forward (GAP-C5)
3. Complete Multi-Stage Exits (GAP-E5)
4. Add Order Type Selection (GAP-E6)
5. Create Binary Executables (GAP-S4)

### Priority 4: Polish (Week 7-8)
1. Add Logging (GAP-S9)
2. Auto-Resume for Breakers (GAP-S8)
3. Deploy Grafana Dashboard (GAP-M5)
4. Performance Benchmarking (GAP-D7)
5. Documentation Updates

---

## 9. CONCLUSION

The MFT Swing-Scalp System implementation has solid code structure but **significant gaps prevent production deployment**. 

**Critical Findings**:
1. **Core algorithms are broken or fake**: BBW MTF computes on single bars, ONNX inference is simulated, correlation detector calculates garbage
2. **No IPC between Rust and Python**: Entire multi-language architecture is non-functional
3. **Missing critical modules**: Universe screener, transfer learning, config swapper not implemented
4. **Incomplete data pipeline**: OI and liquidations hardcoded to zero

**Estimated effort to production-ready**: 6-8 weeks with 2 engineers focused on Priority 1 items.

**Recommendation**: The current implementation is suitable for **learning and prototyping only**. Do NOT deploy for live trading until Priority 1 gaps are resolved. Focus on establishing a working end-to-end pipeline with correct algorithms before adding features.
