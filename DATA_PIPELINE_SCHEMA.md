# MFT Swing-Scalp Data Pipeline Schema

## Overview
This document defines all data sources, raw fields, and computed derivatives for the MFT Swing-Scalp System. The pipeline ingests market data from Hyperliquid, computes technical indicators and ML features, and routes signals to the execution engine.

---

## 1. Primary Data Sources

### 1.1 Hyperliquid WebSocket (Real-Time)
**Endpoint:** `wss://api.hyperliquid.xyz/info`  
**Purpose:** Real-time bar updates, order book, trades  
**Update Frequency:** ~100ms (tick-level), aggregated to 5m/15m/1H bars

| Field | Type | Description | Example |
|-------|------|-------------|---------|
| `coin` | string | Asset ticker | "BTC", "ETH" |
| `side` | enum | Trade side (A=ask, B=bid) | "B" |
| `px` | float | Trade price (USD) | 67234.50 |
| `sz` | float | Trade size (coins) | 0.152 |
| `time` | int64 | Unix timestamp (ms) | 1712345678901 |
| `hash` | string | Transaction hash | "0xabc123..." |

### 1.2 Hyperliquid REST API (Historical Backfill)
**Endpoint:** `https://api.hyperliquid.xyz/info`  
**Purpose:** Historical OHLCV candles for backtesting and warm-up  
**Rate Limit:** 10 requests/second  

| Endpoint | Parameters | Returns |
|----------|------------|---------|
| `/candles` | `coin`, `interval`, `startTime`, `endTime` | Array of OHLCV bars |
| `/info` | `type`: "meta" | Instrument metadata (tick size, lot size) |
| `/info` | `type`: "allMids" | Current mid-prices for all perps |
| `/info` | `type`: "fundingHistory" | Historical funding rates |

### 1.3 Hyperliquid L2 Order Book (Real-Time)
**Endpoint:** `wss://api.hyperliquid.xyz/info` (subscription: `l2Book`)  
**Purpose:** Order book imbalance, liquidity depth  
**Update Frequency:** ~50ms

| Field | Type | Description |
|-------|------|-------------|
| `coin` | string | Asset ticker |
| `levels` | array[[price, size], ...] | Bid/ask levels (top 20) |
| `time` | int64 | Snapshot timestamp (ms) |

---

## 2. Raw Bar Schema (OHLCV)

**Storage Format:** Apache Parquet (NautilusTrader `BarDataWrangler` compatible)  
**Timeframes:** 5-minute, 15-minute, 1-hour  
**Partitioning:** By `instrument_id` and `date`

```python
@dataclass
class Bar:
    instrument_id: str        # "BTC-PERP-HYPERLIQUID"
    bar_type: str             # "5-MINUTE-LAST-INTERNAL"
    open: float               # USD
    high: float               # USD
    low: float                # USD
    close: float              # USD
    volume: float             # Quote currency (USD)
    trades: int64             # Number of trades
    timestamp_ns: int64       # Nanoseconds since epoch
    start_ns: int64           # Bar start (nanos)
    end_ns: int64             # Bar end (nanos)
```

---

## 3. Computed Derivatives

### 3.1 Technical Indicators (Rust Engine)

#### Volatility Regime Indicators
| Indicator | Formula | Lookback | Output Range | Purpose |
|-----------|---------|----------|--------------|---------|
| **BBW Z-Score** | `(BBW_current - BBW_mean_100) / BBW_std_100` | 100 bars | (-∞, +∞) | Volatility regime detection |
| **Bollinger Band Width** | `(UpperBand - LowerBand) / SMA20` | 20 bars | (0, +∞) | Normalized volatility |
| **Sample Std Dev** | `sqrt(Σ(x - μ)² / (N-1))` | 20 bars | (0, +∞) | Financial convention |

#### Trend Regime Indicators
| Indicator | Formula | Lookback | Output Range | Purpose |
|-----------|---------|----------|--------------|---------|
| **ADX (Wilder's)** | `EMA_smooth(DX, 14)` where `DX = \|+DI - -DI\| / (+DI + -DI)` | 14 bars | (0, 100) | Trend strength |
| **+DI** | `100 × EMA(+DM, 14) / ATR(14)` | 14 bars | (0, 100) | Upward momentum |
| **-DI** | `100 × EMA(-DM, 14) / ATR(14)` | 14 bars | (0, 100) | Downward momentum |
| **ATR (True Range)** | `EMA(max(H-L, \|H-C_prev\|, \|L-C_prev\|), 14)` | 14 bars | (0, +∞) | Stop-loss distance |
| **CHOP (Choppiness)** | `100 × log10(ATR_sum / (High_max - Low_min)) / log10(N)` | 14 bars | (0, 100) | Ranging vs trending |
| **EMA Crossover Signal** | `sign(EMA9 - EMA21)` | 9, 21 bars | {-1, 0, +1} | Trend direction |

#### Momentum Indicators
| Indicator | Formula | Lookback | Output Range | Purpose |
|-----------|---------|----------|--------------|---------|
| **ROC (Rate of Change)** | `(Close - Close_n) / Close_n × 100` | 10 bars | (-∞, +∞) | Price momentum |
| **RSI** | `100 - 100 / (1 + AvgGain/AvgLoss)` | 14 bars | (0, 100) | Overbought/oversold |

### 3.2 Cross-Asset Indicators
| Indicator | Formula | Assets | Output Range | Purpose |
|-----------|---------|--------|--------------|---------|
| **BTC/ETH Correlation** | `Pearson(log_returns_BTC, log_returns_ETH)` | BTC, ETH | (-1, +1) | Regime routing |
| **Log Returns** | `ln(P_t / P_{t-1})` | All assets | (-∞, +∞) | Stationary series for correlation |

### 3.3 Market Microstructure (Python Layer)
| Indicator | Formula | Source | Output Range | Purpose |
|-----------|---------|--------|--------------|---------|
| **Order Book Imbalance** | `Σ(bid_size) / (Σ(bid_size) + Σ(ask_size))` | L2 top 5 levels | (0, 1) | Short-term directional bias |
| **Bid-Ask Spread** | `(BestAsk - BestBid) / MidPrice` | L2 top level | (0, +∞) | Liquidity cost estimate |
| **Volume-Weighted Mid** | `(Σ(bid_px×size) + Σ(ask_px×size)) / TotalSize` | L2 top 10 levels | USD | Fair value estimate |

### 3.4 Fundamental/On-Chain (REST Polling)
| Indicator | Source | Frequency | Output Range | Purpose |
|-----------|--------|-----------|--------------|---------|
| **Funding Rate (1H)** | `/info?type=fundingHistory` | Every hour | (-0.01, +0.01) | Carry cost, sentiment |
| **Funding Rate Z-Score** | `(FR_current - FR_mean_100) / FR_std_100` | 100 hours | (-∞, +∞) | Extreme positioning |
| **Open Interest** | `/info?type=allMids` + position data | Every 5 min | (0, +∞) | Market participation |
| **OI Change Rate** | `(OI_t - OI_{t-1}) / OI_{t-1}` | 1-hour delta | (-1, +∞) | Momentum confirmation |

---

## 4. ML Feature Vector Schema

**Total Features:** 24  
**Input to:** ONNX model (LightGBM exported)  
**Normalization:** Z-score (training set mean/std stored in config)

| Index | Feature Name | Source | Transformation | Training Mean | Training Std |
|-------|--------------|--------|----------------|---------------|--------------|
| 0 | `bbw_zscore_5m` | BBW Z-Score | Raw | 0.0 | 1.0 |
| 1 | `bbw_zscore_15m` | BBW Z-Score | Raw | 0.0 | 1.0 |
| 2 | `bbw_zscore_1h` | BBW Z-Score | Raw | 0.0 | 1.0 |
| 3 | `adx_1h` | ADX | Raw / 100 | 0.25 | 0.15 |
| 4 | `chop_1h` | CHOP | Raw / 100 | 0.45 | 0.20 |
| 5 | `ema_cross_signal` | EMA Crossover | {-1, 0, +1} | 0.05 | 0.70 |
| 6 | `roc_10_1h` | ROC | Raw / 100 | 0.0 | 0.03 |
| 7 | `rsi_14_1h` | RSI | (Raw - 50) / 50 | 0.0 | 0.25 |
| 8 | `btc_eth_corr_24h` | Correlation | Rolling 24H | 0.75 | 0.15 |
| 9 | `funding_rate_zscore` | Funding Rate | Z-scored | 0.0 | 1.0 |
| 10 | `oi_change_rate_1h` | Open Interest | Percentage | 0.01 | 0.05 |
| 11 | `order_book_imbalance` | L2 Book | Raw | 0.50 | 0.20 |
| 12 | `spread_bps` | Bid-Ask Spread | Basis points | 5.0 | 3.0 |
| 13 | `volume_ratio_5m` | Volume | `Vol_5m / Vol_5m_mean_100` | 1.0 | 0.40 |
| 14 | `atr_norm_1h` | ATR | `ATR / Close` | 0.015 | 0.008 |
| 15 | `high_low_range_norm` | Range | `(H-L) / Close` | 0.02 | 0.01 |
| 16 | `close_position_in_range` | Position | `(Close - Low) / (High - Low)` | 0.50 | 0.25 |
| 17 | `momentum_acceleration` | ROC | `ROC_5 - ROC_10` | 0.0 | 0.02 |
| 18 | `volatility_regime_flag` | BBW | Binary (1 if BBW > 1σ) | 0.30 | 0.46 |
| 19 | `trend_strength_flag` | ADX | Binary (1 if ADX > 25) | 0.40 | 0.49 |
| 20 | `time_of_day_sin` | Timestamp | `sin(2π × hour/24)` | 0.0 | 0.71 |
| 21 | `time_of_day_cos` | Timestamp | `cos(2π × hour/24)` | 0.0 | 0.71 |
| 22 | `day_of_week_sin` | Timestamp | `sin(2π × dow/7)` | 0.0 | 0.65 |
| 23 | `day_of_week_cos` | Timestamp | `cos(2π × dow/7)` | 0.0 | 0.65 |

**Label Scheme (Training Only):**
- **Method:** Triple Barrier Method
- **TP Barrier:** `Entry + 1.5 × ATR`
- **SL Barrier:** `Entry - 2.0 × ATR`
- **Time Horizon:** 4 hours (16 bars @ 15m)
- **Label:** `1` if TP hit first, `0` otherwise

---

## 5. Signal Output Schema

```python
@dataclass
class SignalOutput:
    signal_type: str          # "SwingLong", "SwingShort", "ScalpLong", "ScalpShort"
    instrument_id: str        # "BTC-PERP-HYPERLIQUID"
    confluence_score: float   # [0.0, 1.0]
    confidence: float         # [0.0, 1.0] (ML + Bayesian shrinkage)
    position_size_pct: float  # [0.0, 0.05] (Kelly-adjusted)
    entry_price: float        # USD (current mid-price)
    stop_loss: float          # USD (ATR-based)
    take_profit_1: float      # USD (1.5× ATR)
    take_profit_2: float      # USD (3.0× ATR)
    expiry_ns: int64          # Nanoseconds until time-based exit
    timestamp_ns: int64       # Signal generation time
    feature_vector: List[float]  # 24 features (for audit trail)
    regime_state: str         # "trending_up", "trending_down", "ranging"
```

---

## 6. Data Flow Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                    HYPERLIQUID EXCHANGE                      │
│  ┌──────────┐  ┌──────────┐  ┌──────────┐  ┌──────────┐   │
│  │  Trades  │  │ L2 Book  │  │ Funding  │  │   OI     │   │
│  │   (WS)   │  │   (WS)   │  │  (REST)  │  │  (REST)  │   │
│  └────┬─────┘  └────┬─────┘  └────┬─────┘  └────┬─────┘   │
└───────┼─────────────┼─────────────┼─────────────┼──────────┘
        │             │             │             │
        ▼             ▼             ▼             ▼
┌─────────────────────────────────────────────────────────────┐
│                  DATA INGESTION LAYER (Python)               │
│  ┌──────────────────────────────────────────────────────┐   │
│  │  NautilusTrader DataClient + Custom WebSocket Handler │   │
│  └──────────────────────────────────────────────────────┘   │
│           │                    │                    │        │
│           ▼                    ▼                    ▼        │
│  ┌─────────────────┐  ┌─────────────────┐  ┌──────────────┐ │
│  │  Bar Aggregator │  │  Order Book     │  │  Fund/OI     │ │
│  │  (5m, 15m, 1H)  │  │  Cache          │  │  Poller      │ │
│  └────────┬────────┘  └────────┬────────┘  └──────┬───────┘ │
└───────────┼────────────────────┼─────────────────┼──────────┘
            │                    │                 │
            ▼                    ▼                 ▼
┌─────────────────────────────────────────────────────────────┐
│                   FEATURE ENGINEERING (Rust)                 │
│  ┌──────────────────────────────────────────────────────┐   │
│  │  SignalRouter.update(bars_5m, bars_15m, bars_1H,     │   │
│  │                    order_book, funding, oi)          │   │
│  └──────────────────────────────────────────────────────┘   │
│           │                    │                    │        │
│           ▼                    ▼                    ▼        │
│  ┌─────────────────┐  ┌─────────────────┐  ┌──────────────┐ │
│  │  RegimeFilter   │  │  BBW Z-Score    │  │  Correlation │ │
│  │  (ADX, CHOP)    │  │  (MTF)          │  │  Detector    │ │
│  └────────┬────────┘  └────────┬────────┘  └──────┬───────┘ │
│           │                    │                 │          │
│           └────────────────────┴─────────────────┘           │
│                              │                               │
│                              ▼                               │
│  ┌──────────────────────────────────────────────────────┐   │
│  │  ML Inference (ONNX Runtime)                         │   │
│  │  Input: 24-feature vector                            │   │
│  │  Output: (probability, confidence)                   │   │
│  └──────────────────────────────────────────────────────┘   │
│                              │                               │
│                              ▼                               │
│  ┌──────────────────────────────────────────────────────┐   │
│  │  PositionSizer (Kelly + ATR + Liquidity)             │   │
│  └──────────────────────────────────────────────────────┘   │
│                              │                               │
│                              ▼                               │
│  ┌──────────────────────────────────────────────────────┐   │
│  │  CircuitBreakers (Loss streaks, correlation breaks)  │   │
│  └──────────────────────────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────┘
            │
            ▼
┌─────────────────────────────────────────────────────────────┐
│                  SIGNAL OUTPUT (to Execution)                │
│  SignalOutput → NautilusTrader OrderSubmitRequest           │
└─────────────────────────────────────────────────────────────┘
```

---

## 7. Storage Schema (Parquet Files)

### Directory Structure
```
/data/
├── hyperliquid/
│   ├── btc-perp/
│   │   ├── bars_5m/
│   │   │   ├── 2024-01-01.parquet
│   │   │   ├── 2024-01-02.parquet
│   │   │   └── ...
│   │   ├── bars_15m/
│   │   ├── bars_1h/
│   │   └── metadata.json
│   └── eth-perp/
│       └── ...
└── ml_models/
    ├── model_v1.onnx
    ├── feature_stats.json  (training mean/std)
    └── label_schema.json
```

### Parquet Schema (per file)
```python
import pyarrow as pa

bar_schema = pa.schema([
    ('instrument_id', pa.string()),
    ('bar_type', pa.string()),
    ('open', pa.float64()),
    ('high', pa.float64()),
    ('low', pa.float64()),
    ('close', pa.float64()),
    ('volume', pa.float64()),
    ('trades', pa.int64()),
    ('timestamp_ns', pa.int64()),
    ('start_ns', pa.int64()),
    ('end_ns', pa.int64()),
])
```

---

## 8. Data Quality Checks

| Check | Threshold | Action |
|-------|-----------|--------|
| **Bar Continuity** | No gaps > 2× bar interval | Alert + interpolate |
| **Price Sanity** | \|ΔP/P\| < 20% per bar | Reject bar, request replay |
| **Volume Spikes** | Volume > 100× rolling mean | Flag for review |
| **Correlation Bounds** | \|corr\| ≤ 1.0 | Clamp to [-1, 1] |
| **Feature Drift** | \|Z(feature)\| > 5σ | Alert + fallback to heuristics |
| **Timestamp Monotonicity** | `timestamp_ns` always increasing | Drop out-of-order bars |
| **Funding Rate Bounds** | \|FR\| < 0.01 per hour | Alert if exceeded |

---

## 9. Implementation Priority

| Phase | Components | Estimated Effort |
|-------|------------|------------------|
| **Phase 1** | Bar ingestion (5m, 15m, 1H), Parquet storage | 3 days |
| **Phase 2** | Technical indicators (BBW, ADX, CHOP, EMA) | 5 days |
| **Phase 3** | Correlation detector, funding rate polling | 3 days |
| **Phase 4** | Order book imbalance, L2 aggregation | 4 days |
| **Phase 5** | ML feature engineering, normalization | 5 days |
| **Phase 6** | Label generation (Triple Barrier), training pipeline | 7 days |
| **Phase 7** | Backtest harness, walk-forward validation | 5 days |

**Total Estimated Effort:** 32 developer-days (~6.5 weeks for 1 developer, ~3.5 weeks for 2 developers)

---

## 10. References

- NautilusTrader Bar Data: https://nautilustrader.io/docs/bar_data.html
- Hyperliquid API Docs: https://hyperliquid.gitbook.io/hyperliquid-docs/
- Triple Barrier Method: Lopez de Prado, *Advances in Financial Machine Learning* (2018)
- Wilder's ADX: J. Welles Wilder Jr., *New Concepts in Technical Trading Systems* (1978)
