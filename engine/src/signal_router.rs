//! Signal Router: Combines all components for confluence-based routing
//! Uses Nautilus Bar types throughout

use nautilus_models::bar::Bar;
use pyo3::prelude::*;
use crate::{
    types::{SignalType, SignalOutput, ConfluenceScore, CorrelationRegime, MarketRegime},
    bbw_zscore::BbwZscoreEngine,
    regime_filter::RegimeFilter,
    corr_detector::CorrelationDetector,
    ml_inference::{MlInferenceEngine, HeuristicPredictor},
    position_sizing::PositionSizer,
};

#[pyclass]
pub struct SignalRouter {
    bbw_engine: BbwZscoreEngine,
    regime_filter: RegimeFilter,
    corr_detector: CorrelationDetector,
    ml_engine: MlInferenceEngine,
    heuristic: HeuristicPredictor,
    position_sizer: Option<PositionSizer>,
    #[pyo3(get, set)]
    pub min_confluence: f64,
}

#[pymethods]
impl SignalRouter {
    #[new]
    fn new() -> Self {
        Self {
            bbw_engine: BbwZscoreEngine::new(),
            regime_filter: RegimeFilter::new(),
            corr_detector: CorrelationDetector::new(),
            ml_engine: MlInferenceEngine::new(),
            heuristic: HeuristicPredictor::new(),
            position_sizer: None,
            min_confluence: 0.65, // Minimum confluence score to generate signal
        }
    }

    /// Update with new bars (called from Nautilus strategy on_bar())
    fn update(&mut self, bar: &Bar, timeframe: &str) {
        // Update BBW engine for specified timeframe
        self.bbw_engine.update(bar, timeframe);
        
        // Update regime filter (uses 1H bars primarily)
        if timeframe == "1h" {
            self.regime_filter.update(bar);
        }
    }

    /// Update correlation detector with BTC/ETH bars
    fn update_correlation(&mut self, btc_bar: &Bar, eth_bar: &Bar) {
        self.corr_detector.update(btc_bar, eth_bar);
    }

    /// Load ML model for inference
    fn load_ml_model(&mut self, model_path: &str) -> PyResult<()> {
        self.ml_engine.load_model(model_path)
    }

    /// Set position sizer with account balance
    fn set_account_balance(&mut self, balance: f64) {
        self.position_sizer = Some(PositionSizer::new(balance));
    }

    /// Generate signal based on current state
    fn generate_signal(
        &self,
        instrument_id: &str,
        current_price: f64,
        atr: f64,
        volume_24h: f64,
    ) -> PyResult<Option<SignalOutput>> {
        // Get BBW Z-score
        let bbw_zscore = self.bbw_engine.get_mtf_zscore().unwrap_or(0.0);
        
        // Get regime
        let adx = self.regime_filter.adx;
        let chop = self.regime_filter.chop;
        let regime = self.regime_filter.get_regime().unwrap_or("transitioning");
        
        // Get correlation
        let corr = self.corr_detector.current_correlation;
        
        // Get trend direction from EMA crossover (1.0 = uptrend, -1.0 = downtrend, 0.0 = neutral)
        let trend_direction = self.regime_filter.get_trend_direction();
        
        // ML prediction (or fallback to heuristic)
        let ml_confidence = if self.ml_engine.model_loaded {
            let features = vec![bbw_zscore, adx, chop, corr, 1.0, 0.0, 0.0]; // Simplified
            match self.ml_engine.predict(features) {
                Ok((_, conf)) => conf,
                Err(_) => self.heuristic.predict(bbw_zscore, adx, 0.0),
            }
        } else {
            self.heuristic.predict(bbw_zscore, adx, 0.0)
        };

        // Calculate confluence score
        let bbw_component = (bbw_zscore / 3.0).clamp(-1.0, 1.0) * 0.5 + 0.5; // Normalize to [0, 1]
        let regime_component = match regime {
            "trending_strong" => 1.0,
            "trending_weak" => 0.7,
            "ranging" => 0.3,
            _ => 0.5,
        };
        let corr_component = if corr.abs() > 0.8 { 0.9 } else { 0.6 };
        
        let confluence = ConfluenceScore::new(
            bbw_component,
            regime_component,
            ml_confidence,
            corr_component,
        );

        // Check minimum confluence threshold
        if confluence.total < self.min_confluence {
            return Ok(None);
        }

        // Determine signal type based on BOTH BBW/regime AND price direction
        // BBW Z-score gates volatility regime, trend direction determines LONG vs SHORT
        let signal_type = if regime.contains("trending") && bbw_zscore.abs() > 0.5 {
            // Trend-following signals: use actual price direction
            if trend_direction > 0.0 {
                SignalType::SwingLong  // Uptrend confirmed by EMA
            } else if trend_direction < 0.0 {
                SignalType::SwingShort  // Downtrend confirmed by EMA
            } else {
                return Ok(None);  // No clear trend direction
            }
        } else if regime == "ranging" && bbw_zscore.abs() > 1.0 {
            // Mean-reversion scalps in ranging market
            // High BBW = extreme volatility, fade the move
            if trend_direction > 0.0 {
                SignalType::ScalpShort  // Fade the up move
            } else if trend_direction < 0.0 {
                SignalType::ScalpLong  // Fade the down move
            } else {
                // Neutral: use BBW sign as weak directional hint
                if bbw_zscore > 0.0 {
                    SignalType::ScalpShort
                } else {
                    SignalType::ScalpLong
                }
            }
        } else {
            return Ok(None); // No clear signal
        };

        // Calculate stops and targets
        let (stop_loss, take_profit_1, take_profit_2) = calculate_levels(
            current_price,
            atr,
            &signal_type,
        );

        // Calculate position size using PositionSizer if available
        let position_size_pct = if let Some(ref sizer) = self.position_sizer {
            // Use the sizer's calculation with simplified parameters
            // In production, pass full Instrument object for precise calculations
            let stop_distance = (current_price - stop_loss).abs() / current_price;
            if stop_distance > 0.0 {
                // Simplified Kelly-ATR sizing: risk = balance * pct / stop_distance
                // Using heuristic win_rate=0.50, win_loss_ratio=1.5 until ML model trained
                match sizer.calculate_size(stop_distance, 0.50, 1.5, volume_24h) {
                    Ok(size) => {
                        // If size is 0.0 (negative edge), skip signal generation
                        if size <= 0.0 {
                            return Ok(None);
                        }
                        size.clamp(0.005, 0.05)
                    },
                    Err(_) => return Ok(None), // Skip signal on error
                }
            } else {
                return Ok(None);  // No trade if stop distance is zero
            }
        } else {
            0.02  // Conservative default when no sizer configured
        };

        let timestamp_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos() as u64;

        let expiry_ns = if signal_type.is_scalp() {
            Some(timestamp_ns + 3600_000_000_000u64) // 1 hour for scalps
        } else {
            Some(timestamp_ns + 86400_000_000_000u64) // 24 hours for swings
        };

        Ok(Some(SignalOutput::new(
            signal_type,
            instrument_id.to_string(),
            timestamp_ns,
            confluence.total,
            ml_confidence,
            current_price,
            stop_loss,
            take_profit_1,
            take_profit_2,
            position_size_pct,
            "GTC".to_string(),
            expiry_ns,
        )))
    }

    /// Get current system status
    fn get_status(&self) -> String {
        format!(
            "SignalRouter: BBW={:.3}, ADX={:.1}, CHOP={:.1}, CORR={:.3}",
            self.bbw_engine.get_mtf_zscore().unwrap_or(0.0),
            self.regime_filter.adx,
            self.regime_filter.chop,
            self.corr_detector.current_correlation
        )
    }
}

fn calculate_levels(price: f64, atr: f64, signal_type: &SignalType) -> (f64, f64, f64) {
    match signal_type {
        SignalType::SwingLong | SignalType::ScalpLong => {
            let sl = price - atr * 2.0;
            let tp1 = price + atr * 1.5;
            let tp2 = price + atr * 3.0;
            (sl, tp1, tp2)
        }
        SignalType::SwingShort | SignalType::ScalpShort => {
            let sl = price + atr * 2.0;
            let tp1 = price - atr * 1.5;
            let tp2 = price - atr * 3.0;
            (sl, tp1, tp2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_level_calculation() {
        let (sl, tp1, tp2) = calculate_levels(100.0, 2.0, &SignalType::SwingLong);
        assert!(sl < 100.0);
        assert!(tp1 > 100.0);
        assert!(tp2 > tp1);
    }
}
