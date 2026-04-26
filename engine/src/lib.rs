//! MFT Swing-Scalp Engine Core Library
//! 
//! This library provides the core signal processing, ML inference,
//! and risk management components for the MFT trading system.

pub mod bbw_zscore;
pub mod regime_filter;
pub mod corr_detector;
pub mod ml_inference;
pub mod position_sizing;
pub mod signal_router;
pub mod types;
pub mod circuit_breakers;

pub use bbw_zscore::BbwZscoreEngine;
pub use regime_filter::RegimeFilter;
pub use corr_detector::CorrelationDetector;
pub use ml_inference::MlInference;
pub use position_sizing::PositionSizer;
pub use signal_router::SignalRouter;
pub use types::*;
pub use circuit_breakers::CircuitBreaker;
