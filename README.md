# MFT Swing-Scalp System

A self-optimizing, multi-asset, mid-frequency trading (MFT) engine for >5-minute swing-scalps targeting Hyperliquid.

## Architecture

```
┌─────────────────────────────────────────────────────┐
│                    DATA LAYER                        │
│  • backfill_hyperliquid.py - Async data fetching    │
│  • Parquet storage with strict lag rules            │
└─────────────────────────────────────────────────────┘
                          ↓
┌─────────────────────────────────────────────────────┐
│                CALIBRATION LAYER                     │
│  • ml_training.py - LightGBM → ONNX export          │
│  • PurgedKFold splits + Pareto selection            │
└─────────────────────────────────────────────────────┘
                          ↓
┌─────────────────────────────────────────────────────┐
│              SIGNAL ENGINE (Rust)                    │
│  • bbw_zscore.rs - Multi-timeframe BBW Z-Score      │
│  • regime_filter.rs - ADX/Choppiness classification │
│  • corr_detector.rs - Dynamic correlation routing   │
│  • ml_inference.rs - ONNX inference + shrinkage     │
│  • position_sizing.rs - Kelly-ATR-Liquidity model   │
│  • signal_router.rs - Signal confluence logic       │
│  • circuit_breakers.rs - Safety mechanisms          │
└─────────────────────────────────────────────────────┘
                          ↓
┌─────────────────────────────────────────────────────┐
│           EXECUTION (NautilusTrader)                 │
│  • nautilus_strategy.py - Strategy integration      │
│  • Multi-stage exits: TP1/Z-decay/Trail             │
└─────────────────────────────────────────────────────┘
                          ↓
┌─────────────────────────────────────────────────────┐
│              MONITORING                              │
│  • metrics.py - Brier/KL/Prometheus/Grafana         │
└─────────────────────────────────────────────────────┘
```

## Directory Structure

```
/workspace/
├── data/
│   └── backfill_hyperliquid.py    # Data pipeline
├── calibrator/
│   └── ml_training.py             # ML training pipeline
├── engine/
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs                 # Library entry point
│       ├── types.rs               # Core type definitions
│       ├── bbw_zscore.rs          # BBW Z-Score engine
│       ├── regime_filter.rs       # Regime classification
│       ├── corr_detector.rs       # Correlation detection
│       ├── ml_inference.rs        # ONNX inference
│       ├── position_sizing.rs     # Position sizing
│       ├── signal_router.rs       # Signal routing
│       └── circuit_breakers.rs    # Circuit breakers
├── execution/
│   └── nautilus_strategy.py       # NautilusTrader strategy
├── monitoring/
│   └── metrics.py                 # Monitoring & metrics
├── config/
│   └── calibrated/                # Calibrated configs
└── models/                        # Trained models
```

## Quick Start

### 1. Backfill Data

```bash
python data/backfill_hyperliquid.py --symbol SOL --start 2024-01-01 --end 2024-07-01
```

### 2. Train ML Model

```bash
python calibrator/ml_training.py --symbol SOL --data data/SOL_HL_mft_5m.parquet
```

### 3. Build Rust Engine

```bash
cd engine
cargo build --release
```

### 4. Run Paper Trading

```bash
nautilus run live --config execution/config_hyperliquid.py
```

## Key Features

- **BBW Z-Score MTF**: Volatility regime detection across 5m/15m/1H timeframes
- **ML Filtering**: LightGBM → ONNX with Bayesian confidence shrinkage
- **Dynamic Correlation**: BTC/ETH baseline routing with hysteresis
- **Adaptive Sizing**: Kelly-ATR-Liquidity position sizing model
- **Circuit Breakers**: Loss streak, drawdown, correlation break protection
- **Production Monitoring**: Brier calibration, KL drift, Prometheus metrics

## Configuration

Set environment variables in `.env`:

```bash
export ENV_MODE=PAPER
export HL_WALLET_ADDRESS="0x..."
export HL_PRIVATE_KEY="0x..."
export REDIS_URL="redis://localhost:6379/0"
export PROMETHEUS_PORT="9090"
```

## Development Roadmap

See `OPSPEC HYPERLIQUID .txt` for full specification including:
- Phase 1-5 development timeline
- Detailed module specifications
- Alert thresholds and monitoring setup
- Cold-start bootstrap protocol
