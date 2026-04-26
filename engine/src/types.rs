//! Core type definitions using NautilusTrader native types

use nautilus_models::{
    bar::Bar,
    instrument::Instrument,
    enums::{OrderSide, OrderType as NautilusOrderType},
    price::Price,
    quantity::Quantity,
    currency::Currency,
};
use nautilus_core::time::UnixNanos;
use pyo3::prelude::*;
use serde::{Deserialize, Serialize};

/// Signal types supported by the engine
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[pyclass]
pub enum SignalType {
    SwingLong,
    SwingShort,
    ScalpLong,
    ScalpShort,
}

#[pymethods]
impl SignalType {
    /// Check if signal is for swing trading
    fn is_swing(&self) -> bool {
        matches!(self, SignalType::SwingLong | SignalType::SwingShort)
    }

    /// Check if signal is for scalp trading
    fn is_scalp(&self) -> bool {
        matches!(self, SignalType::ScalpLong | SignalType::ScalpShort)
    }
}

/// Correlation regime for baseline routing
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[pyclass]
pub enum CorrelationRegime {
    HighPositive,   // BTC-ETH corr > 0.8
    LowPositive,    // 0.5 < corr <= 0.8
    Neutral,        // -0.5 <= corr <= 0.5
    Negative,       // corr < -0.5
}

/// Market regime classification
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[pyclass]
pub enum MarketRegime {
    TrendingStrong,  // ADX > 30
    TrendingWeak,    // 20 < ADX <= 30
    Ranging,         // CHOP > 61.8
    Transitioning,   // Mixed signals
}

/// Confluence score components
#[derive(Debug, Clone, Serialize, Deserialize)]
#[pyclass]
pub struct ConfluenceScore {
    pub bbw_score: f64,      // BBW Z-score contribution
    pub regime_score: f64,   // Regime filter contribution
    pub ml_score: f64,       // ML inference contribution
    pub corr_score: f64,     // Correlation regime contribution
    pub total: f64,          // Weighted sum
}

#[pymethods]
impl ConfluenceScore {
    #[new]
    fn new(bbw: f64, regime: f64, ml: f64, corr: f64) -> Self {
        let total = bbw * 0.3 + regime * 0.25 + ml * 0.3 + corr * 0.15;
        Self {
            bbw_score: bbw,
            regime_score: regime,
            ml_score: ml,
            corr_score: corr,
            total,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "ConfluenceScore(total={:.3}, bbw={:.3}, regime={:.3}, ml={:.3}, corr={:.3})",
            self.total, self.bbw_score, self.regime_score, self.ml_score, self.corr_score
        )
    }
}

/// Signal output with Nautilus-compatible order parameters
#[derive(Debug, Clone, Serialize, Deserialize)]
#[pyclass]
pub struct SignalOutput {
    #[pyo3(get)]
    pub signal_type: SignalType,
    #[pyo3(get)]
    pub instrument_id: String,
    #[pyo3(get)]
    pub timestamp_ns: u64,
    #[pyo3(get)]
    pub confluence_score: f64,
    #[pyo3(get)]
    pub confidence: f64,
    #[pyo3(get)]
    pub entry_price: f64,
    #[pyo3(get)]
    pub stop_loss: f64,
    #[pyo3(get)]
    pub take_profit_1: f64,
    #[pyo3(get)]
    pub take_profit_2: f64,
    #[pyo3(get)]
    pub position_size_pct: f64,
    #[pyo3(get)]
    pub time_in_force: String,
    #[pyo3(get)]
    pub expiry_ns: Option<u64>,
}

#[pymethods]
impl SignalOutput {
    #[new]
    #[allow(clippy::too_many_arguments)]
    fn new(
        signal_type: SignalType,
        instrument_id: String,
        timestamp_ns: u64,
        confluence_score: f64,
        confidence: f64,
        entry_price: f64,
        stop_loss: f64,
        take_profit_1: f64,
        take_profit_2: f64,
        position_size_pct: f64,
        time_in_force: String,
        expiry_ns: Option<u64>,
    ) -> Self {
        Self {
            signal_type,
            instrument_id,
            timestamp_ns,
            confluence_score,
            confidence,
            entry_price,
            stop_loss,
            take_profit_1,
            take_profit_2,
            position_size_pct,
            time_in_force,
            expiry_ns,
        }
    }

    fn __repr__(&self) -> String {
        format!(
            "SignalOutput(type={:?}, instrument={}, score={:.3}, conf={:.3}, entry={})",
            self.signal_type, self.instrument_id, self.confluence_score, self.confidence, self.entry_price
        )
    }

    /// Convert to Nautilus OrderSide
    fn order_side(&self) -> &str {
        match self.signal_type {
            SignalType::SwingLong | SignalType::ScalpLong => "BUY",
            SignalType::SwingShort | SignalType::ScalpShort => "SELL",
        }
    }

    /// Check if signal is for swing trading
    fn is_swing(&self) -> bool {
        matches!(self.signal_type, SignalType::SwingLong | SignalType::SwingShort)
    }

    /// Check if signal is for scalp trading
    fn is_scalp(&self) -> bool {
        matches!(self.signal_type, SignalType::ScalpLong | SignalType::ScalpShort)
    }
}

/// Input features for signal generation (derived from Nautilus Bars)
#[derive(Debug, Clone)]
pub struct SignalInput {
    pub bars_5m: Vec<Bar>,
    pub bars_15m: Vec<Bar>,
    pub bars_1h: Vec<Bar>,
    pub btc_bars_1h: Vec<Bar>,   // For correlation
    pub eth_bars_1h: Vec<Bar>,   // For correlation
    pub account_balance: f64,
    pub current_position: Option<f64>, // Current position size (signed)
}

impl SignalInput {
    pub fn new(
        bars_5m: Vec<Bar>,
        bars_15m: Vec<Bar>,
        bars_1h: Vec<Bar>,
        btc_bars_1h: Vec<Bar>,
        eth_bars_1h: Vec<Bar>,
        account_balance: f64,
        current_position: Option<f64>,
    ) -> Self {
        Self {
            bars_5m,
            bars_15m,
            bars_1h,
            btc_bars_1h,
            eth_bars_1h,
            account_balance,
            current_position,
        }
    }

    /// Get latest close price from 5m bars
    pub fn latest_close(&self) -> Option<f64> {
        self.bars_5m.last().map(|b| b.close.as_f64())
    }

    /// Get timestamp of latest bar
    pub fn latest_timestamp(&self) -> Option<UnixNanos> {
        self.bars_5m.last().map(|b| b.ts_event)
    }
}

/// Circuit breaker status
#[derive(Debug, Clone, Serialize, Deserialize)]
#[pyclass]
pub struct CircuitBreakerStatus {
    #[pyo3(get)]
    pub is_active: bool,
    #[pyo3(get)]
    pub reason: String,
    #[pyo3(get)]
    pub triggered_at: u64,
    #[pyo3(get)]
    pub cooldown_remaining_ms: u64,
}

#[pymethods]
impl CircuitBreakerStatus {
    fn __repr__(&self) -> String {
        if self.is_active {
            format!(
                "CircuitBreakerStatus(ACTIVE: {}, remaining={}ms)",
                self.reason, self.cooldown_remaining_ms
            )
        } else {
            "CircuitBreakerStatus(INACTIVE)".to_string()
        }
    }
}
