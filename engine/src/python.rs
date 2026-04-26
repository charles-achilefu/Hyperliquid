//! PyO3 Python bindings for NautilusTrader integration
//! Exposes Rust engine as Python module for direct use in Nautilus strategies

use pyo3::prelude::*;
use crate::{
    types::{SignalType, SignalOutput, ConfluenceScore, CorrelationRegime, MarketRegime, CircuitBreakerStatus},
    bbw_zscore::BbwZscoreEngine,
    regime_filter::RegimeFilter,
    corr_detector::CorrelationDetector,
    ml_inference::{MlInferenceEngine, HeuristicPredictor},
    position_sizing::PositionSizer,
    signal_router::SignalRouter,
    circuit_breakers::CircuitBreakerManager,
};

/// MFT Swing-Scalp Engine - High-performance signal generation for NautilusTrader
#[pymodule]
fn mft_engine(_py: Python, m: &PyModule) -> PyResult<()> {
    // Types
    m.add_class::<SignalType>()?;
    m.add_class::<CorrelationRegime>()?;
    m.add_class::<MarketRegime>()?;
    m.add_class::<ConfluenceScore>()?;
    m.add_class::<SignalOutput>()?;
    m.add_class::<CircuitBreakerStatus>()?;

    // Core engines
    m.add_class::<BbwZscoreEngine>()?;
    m.add_class::<RegimeFilter>()?;
    m.add_class::<CorrelationDetector>()?;
    m.add_class::<MlInferenceEngine>()?;
    m.add_class::<HeuristicPredictor>()?;
    m.add_class::<PositionSizer>()?;
    
    // Main router
    m.add_class::<SignalRouter>()?;
    
    // Safety
    m.add_class::<CircuitBreakerManager>()?;

    // Module metadata
    m.add("__version__", "0.1.0")?;
    m.add("__author__", "MFT Trading System")?;

    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_module_import() {
        // This test verifies the module can be built
        assert!(true);
    }
}
