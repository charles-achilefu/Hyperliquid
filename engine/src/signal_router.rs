//! Signal Router Module
//! 
//! Combines all signal components (BBW Z-Score, regime filter, ML inference,
//! correlation detector) to generate final trading signals.

use crate::types::{CorrelationRegime, OHLCV, SignalInput, SignalOutput, SignalType};
use crate::bbw_zscore::BbwZscoreEngine;
use crate::regime_filter::RegimeFilter;
use crate::corr_detector::CorrelationDetector;
use crate::ml_inference::MlInference;
use crate::position_sizing::PositionSizer;

/// Minimum confidence for signal generation
pub const MIN_SIGNAL_CONFIDENCE: f32 = 0.6;

/// Signal Router - combines all components
pub struct SignalRouter {
    /// BBW Z-Score engine
    bbw_engine: BbwZscoreEngine,
    /// Regime filter
    regime_filter: RegimeFilter,
    /// Correlation detector
    corr_detector: CorrelationDetector,
    /// ML inference engine
    ml_inference: Option<MlInference>,
    /// Position sizer
    position_sizer: PositionSizer,
    /// BTC price for correlation
    btc_price: f64,
}

impl SignalRouter {
    pub fn new() -> Self {
        SignalRouter {
            bbw_engine: BbwZscoreEngine::new(),
            regime_filter: RegimeFilter::new(),
            corr_detector: CorrelationDetector::new(),
            ml_inference: None,
            position_sizer: PositionSizer::new(),
            btc_price: 0.0,
        }
    }

    /// Set ML model path
    pub fn with_ml_model<P: AsRef<std::path::Path>>(&mut self, model_path: P) -> Result<(), String> {
        let mut ml = MlInference::new(model_path);
        ml.load(None)?;
        self.ml_inference = Some(ml);
        Ok(())
    }

    /// Update BTC price for correlation tracking
    pub fn update_btc_price(&mut self, price: f64) {
        self.btc_price = price;
    }

    /// Process a single bar and generate signal
    pub fn process_bar(
        &mut self,
        input: SignalInput,
        asset_profile: &crate::types::AssetProfile,
    ) -> SignalOutput {
        // Update internal state
        self.regime_filter.update(&input.ohlcv);
        
        if self.btc_price > 0.0 {
            self.corr_detector.update(input.ohlcv.close, self.btc_price);
        }

        // Get regime classification
        let regime_result = self.regime_filter.classify_regime();
        
        // Get correlation regime
        let corr_result = self.corr_detector.classify_regime();

        // Get BBW Z-Score state
        let bbw_state = self.bbw_engine.get_mtf_state().unwrap_or_default();

        // Build ML input
        let ml_input = SignalInput {
            timestamp: input.timestamp,
            ohlcv: input.ohlcv.clone(),
            cvd: input.cvd,
            cvd_delta: input.cvd_delta,
            funding_rate: input.funding_rate,
            bbw_z_5m: bbw_state.zscore_5m,
            bbw_z_15m: bbw_state.zscore_15m,
            adx_14: regime_result.adx,
            choppiness_14: regime_result.choppiness,
            btc_correlation: corr_result.long_corr as f32,
            regime: corr_result.regime,
        };

        // Get ML prediction if available
        let ml_confidence = if let Some(ref mut ml) = self.ml_inference {
            match ml.predict(&ml_input) {
                Ok(pred) if !pred.rejected => pred.confidence * pred.probability,
                _ => 0.5,
            }
        } else {
            0.5
        };

        // Combine signals
        let signal = self.combine_signals(
            &input,
            &bbw_state,
            &regime_result,
            &corr_result,
            ml_confidence,
        );

        // Calculate position size if we have a signal
        if signal != SignalType::Flat {
            let current_atr_pct = (input.ohlcv.high - input.ohlcv.low) / input.ohlcv.close as f32;
            let size_result = self.position_sizer.calculate_size(
                asset_profile,
                current_atr_pct,
                ml_confidence,
            );

            let atr = (input.ohlcv.high - input.ohlcv.low) as f64;
            let direction = if signal == SignalType::Long { 1 } else { -1 };
            
            let (tp1, tp2) = self.position_sizer.calculate_take_profits(
                input.ohlcv.close,
                atr,
                direction,
            );
            
            let sl = self.position_sizer.calculate_stop_loss(
                input.ohlcv.close,
                atr,
                direction,
            );

            SignalOutput {
                signal,
                confidence: ml_confidence,
                position_size_pct: size_result.size_pct,
                stop_loss: sl,
                take_profit_1: tp1,
                take_profit_2: tp2,
                reason: self.generate_reason(&bbw_state, &regime_result, &corr_result),
            }
        } else {
            SignalOutput {
                signal: SignalType::Flat,
                confidence: 0.0,
                position_size_pct: 0.0,
                stop_loss: 0.0,
                take_profit_1: 0.0,
                take_profit_2: 0.0,
                reason: "No confluence".to_string(),
            }
        }
    }

    /// Combine multiple signal sources
    fn combine_signals(
        &self,
        input: &SignalInput,
        bbw_state: &crate::bbw_zscore::BbwZscoreState,
        regime_result: &crate::regime_filter::RegimeResult,
        corr_result: &crate::corr_detector::CorrelationResult,
        ml_confidence: f32,
    ) -> SignalType {
        let mut long_score = 0.0;
        let mut short_score = 0.0;

        // BBW Z-Score signal (expansion breakout)
        if bbw_state.zscore_5m > 1.5 && bbw_state.zscore_15m > 1.0 {
            long_score += 0.3;
        } else if bbw_state.zscore_5m < -1.5 && bbw_state.zscore_15m < -1.0 {
            short_score += 0.3;
        }

        // Regime filter (trend following)
        if regime_result.trend_direction > 0 && regime_result.adx > 25.0 {
            long_score += 0.25;
        } else if regime_result.trend_direction < 0 && regime_result.adx > 25.0 {
            short_score += 0.25;
        }

        // ML confidence boost
        if ml_confidence > 0.7 {
            long_score += ml_confidence * 0.3;
        } else if ml_confidence < 0.3 {
            short_score += (1.0 - ml_confidence) * 0.3;
        }

        // Correlation regime adjustment
        if corr_result.baseline_recommended {
            // Strong correlation - follow baseline (BTC)
            // This would check BTC direction in production
            long_score *= 1.1;
        }

        // Determine signal
        let total_confidence = long_score + short_score;
        
        if total_confidence < MIN_SIGNAL_CONFIDENCE {
            SignalType::Flat
        } else if long_score > short_score {
            SignalType::Long
        } else {
            SignalType::Short
        }
    }

    /// Generate human-readable reason for signal
    fn generate_reason(
        &self,
        bbw_state: &crate::bbw_zscore::BbwZscoreState,
        regime_result: &crate::regime_filter::RegimeResult,
        corr_result: &crate::corr_detector::CorrelationResult,
    ) -> String {
        let mut reasons = Vec::new();

        if bbw_state.zscore_5m > 1.5 {
            reasons.push("BBW expansion");
        }
        if regime_result.adx > 25.0 {
            reasons.push(&format!("ADX trend ({:.0})", regime_result.adx));
        }
        if corr_result.baseline_recommended {
            reasons.push("Correlated w/ baseline");
        }

        if reasons.is_empty() {
            "Weak signals".to_string()
        } else {
            reasons.join(", ")
        }
    }

    /// Record trade outcome for adaptive sizing
    pub fn record_trade_outcome(&mut self, is_win: bool, pnl_ratio: f32) {
        self.position_sizer.record_trade(is_win, pnl_ratio);
    }

    /// Get current win rate
    pub fn get_win_rate(&self) -> f32 {
        self.position_sizer.get_win_rate()
    }
}

impl Default for SignalRouter {
    fn default() -> Self {
        Self::new()
    }
}
