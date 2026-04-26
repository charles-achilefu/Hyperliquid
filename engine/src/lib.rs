//! MFT Swing-Scalp Engine - NautilusTrader Native Integration
//! 
//! This crate provides high-performance signal generation using NautilusTrader's
//! native Rust types, exposed to Python via PyO3 for seamless integration with
//! NautilusTrader's Python strategy runtime.

pub mod types;
pub mod bbw_zscore;
pub mod regime_filter;
pub mod corr_detector;
pub mod ml_inference;
pub mod position_sizing;
pub mod signal_router;
pub mod circuit_breakers;
pub mod python; // PyO3 bindings

use nautilus_models::bar::Bar;
use nautilus_models::instrument::Instrument;
use nautilus_core::time::UnixNanos;

pub use types::*;
pub use signal_router::SignalRouter;
pub use circuit_breakers::CircuitBreakerManager;
