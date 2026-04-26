//! Core type definitions for the MFT Swing-Scalp Engine

use serde::{Deserialize, Serialize};

/// OHLCV bar data
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OHLCV {
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

/// Correlation regime classification
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CorrelationRegime {
    StrongCoupled,
    WeakCoupled,
    Decoupling,
    Idiosyncratic,
    Transitioning,
}

impl Default for CorrelationRegime {
    fn default() -> Self {
        CorrelationRegime::Transitioning
    }
}

/// Signal type enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SignalType {
    Flat,
    Long,
    Short,
}

impl Default for SignalType {
    fn default() -> Self {
        SignalType::Flat
    }
}

/// Signal output from the engine
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalOutput {
    pub signal: SignalType,
    pub confidence: f32,          // 0.0-1.0
    pub position_size_pct: f32,   // risk % of equity
    pub stop_loss: f64,
    pub take_profit_1: f64,
    pub take_profit_2: f64,
    pub reason: String,
}

impl Default for SignalOutput {
    fn default() -> Self {
        SignalOutput {
            signal: SignalType::Flat,
            confidence: 0.0,
            position_size_pct: 0.0,
            stop_loss: 0.0,
            take_profit_1: 0.0,
            take_profit_2: 0.0,
            reason: String::new(),
        }
    }
}

/// Signal input to the engine
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalInput {
    pub timestamp: i64,
    pub ohlcv: OHLCV,
    pub cvd: f64,
    pub cvd_delta: f32,
    pub funding_rate: f32,
    pub bbw_z_5m: f32,
    pub bbw_z_15m: f32,
    pub adx_14: f32,
    pub choppiness_14: f32,
    pub btc_correlation: f32,
    pub regime: CorrelationRegime,
}

/// Asset profile for order routing
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetProfile {
    pub symbol: String,
    pub avg_atr_15m_pct: f64,
    pub avg_spread_bps: f64,
    pub liquidity_score: f32,
}

/// Circuit breaker reason
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BreakReason {
    LossStreak,
    MaxDrawdown,
    CorrelationBreak,
    LiquidityDrop,
    FundingExtreme,
    MlCalibration,
    DriftDetected,
}

/// Trading state for circuit breakers
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TradingState {
    pub consecutive_losses: u8,
    pub drawdown_24h: f64,
    pub btc_correlation_1h: f64,
    pub liquidity_ratio: f64,
    pub funding_rate: f64,
}

impl Default for TradingState {
    fn default() -> Self {
        TradingState {
            consecutive_losses: 0,
            drawdown_24h: 0.0,
            btc_correlation_1h: 1.0,
            liquidity_ratio: 1.0,
            funding_rate: 0.0,
        }
    }
}

/// Order type for execution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum OrderType {
    Limit { price: f64, post_only: bool },
    Market { slippage_bps: u32 },
    TWAP { duration_minutes: u32, slice_count: u32 },
}

/// ML prediction result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MlPrediction {
    pub probability: f32,
    pub confidence: f32,
    pub rejected: bool,
}
