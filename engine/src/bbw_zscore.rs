//! BBW (Bollinger Band Width) Z-Score Multi-Timeframe Engine
//! 
//! Detects volatility regime shifts by computing Z-scores of BBW
//! across multiple timeframes (5m, 15m, 1H).

use crate::types::OHLCV;

/// Bollinger Band parameters
pub const BB_PERIOD: usize = 20;
pub const BB_STD_DEV: f64 = 2.0;

/// Lookback periods for Z-score calculation
pub const ZSCORE_LOOKBACK: usize = 100;

/// BBW Z-Score thresholds for regime detection
pub const BBW_Z_HIGH: f32 = 1.5;
pub const BBW_Z_LOW: f32 = -1.5;

/// Bollinger Band data
#[derive(Debug, Clone)]
pub struct BollingerBands {
    pub upper: f64,
    pub middle: f64,
    pub lower: f64,
    pub width: f64,
    pub width_pct: f64,
}

/// BBW Z-Score result
#[derive(Debug, Clone)]
pub struct BbwZscoreResult {
    pub bbw: f64,
    pub bbw_pct: f64,
    pub zscore: f32,
    pub percentile: f32,
}

/// Multi-timeframe BBW Z-Score state
#[derive(Debug, Clone)]
pub struct BbwZscoreState {
    pub bbw_5m: f32,
    pub zscore_5m: f32,
    pub bbw_15m: f32,
    pub zscore_15m: f32,
    pub bbw_1h: f32,
    pub zscore_1h: f32,
}

/// BBW Z-Score engine
pub struct BbwZscoreEngine {
    /// Rolling BBW values for 5m timeframe
    bbw_history_5m: Vec<f64>,
    /// Rolling BBW values for 15m timeframe
    bbw_history_15m: Vec<f64>,
    /// Rolling BBW values for 1H timeframe
    bbw_history_1h: Vec<f64>,
    /// Mean of BBW for 5m
    mean_5m: f64,
    /// Std dev of BBW for 5m
    std_5m: f64,
    /// Mean of BBW for 15m
    mean_15m: f64,
    /// Std dev of BBW for 15m
    std_15m: f64,
    /// Mean of BBW for 1H
    mean_1h: f64,
    /// Std dev of BBW for 1H
    std_1h: f64,
}

impl BbwZscoreEngine {
    pub fn new() -> Self {
        BbwZscoreEngine {
            bbw_history_5m: Vec::with_capacity(ZSCORE_LOOKBACK),
            bbw_history_15m: Vec::with_capacity(ZSCORE_LOOKBACK),
            bbw_history_1h: Vec::with_capacity(ZSCORE_LOOKBACK),
            mean_5m: 0.0,
            std_5m: 0.0,
            mean_15m: 0.0,
            std_15m: 0.0,
            mean_1h: 0.0,
            std_1h: 0.0,
        }
    }

    /// Compute Bollinger Bands for a price series
    pub fn compute_bollinger_bands(prices: &[f64]) -> Option<BollingerBands> {
        if prices.len() < BB_PERIOD {
            return None;
        }

        let recent: Vec<f64> = prices[prices.len() - BB_PERIOD..].to_vec();
        let middle = recent.iter().sum::<f64>() / BB_PERIOD as f64;

        let variance: f64 = recent.iter()
            .map(|p| (p - middle).powi(2))
            .sum::<f64>() / BB_PERIOD as f64;
        let std_dev = variance.sqrt();

        let upper = middle + BB_STD_DEV * std_dev;
        let lower = middle - BB_STD_DEV * std_dev;
        let width = upper - lower;
        let width_pct = width / middle;

        Some(BollingerBands {
            upper,
            middle,
            lower,
            width,
            width_pct,
        })
    }

    /// Update with new bar and compute BBW Z-score
    pub fn update(&mut self, bar: &OHLCV, timeframe: Timeframe) -> Option<BbwZscoreResult> {
        let bb = Self::compute_bollinger_bands(&[bar.close])?;
        
        let (history, mean, std) = match timeframe {
            Timeframe::M5 => (&mut self.bbw_history_5m, &mut self.mean_5m, &mut self.std_5m),
            Timeframe::M15 => (&mut self.bbw_history_15m, &mut self.mean_15m, &mut self.std_15m),
            Timeframe::H1 => (&mut self.bbw_history_1h, &mut self.mean_1h, &mut self.std_1h),
        };

        // Add new BBW value
        history.push(bb.width_pct);
        
        // Keep only last N values
        if history.len() > ZSCORE_LOOKBACK {
            history.remove(0);
        }

        // Need enough data for Z-score
        if history.len() < 20 {
            return None;
        }

        // Update mean and std
        *mean = history.iter().sum::<f64>() / history.len() as f64;
        let variance: f64 = history.iter()
            .map(|v| (v - *mean).powi(2))
            .sum::<f64>() / history.len() as f64;
        *std = variance.sqrt();

        // Compute Z-score
        let zscore = if *std > 0.0 {
            ((bb.width_pct - *mean) / *std) as f32
        } else {
            0.0
        };

        // Compute percentile (simple approximation)
        let percentile = history.iter()
            .filter(|&&v| v < bb.width_pct)
            .count() as f32 / history.len() as f32;

        Some(BbwZscoreResult {
            bbw: bb.width,
            bbw_pct: bb.width_pct,
            zscore,
            percentile,
        })
    }

    /// Batch compute BBW Z-scores for historical data
    pub fn compute_bbw_zscore_batched(
        &self,
        closes: &[f64],
        lookback: usize,
    ) -> Vec<f32> {
        let mut results = Vec::with_capacity(closes.len());
        
        for i in 0..closes.len() {
            if i < BB_PERIOD {
                results.push(0.0);
                continue;
            }

            let window: Vec<f64> = closes[i - BB_PERIOD + 1..=i].to_vec();
            let middle = window.iter().sum::<f64>() / BB_PERIOD as f64;
            let variance: f64 = window.iter()
                .map(|p| (p - middle).powi(2))
                .sum::<f64>() / BB_PERIOD as f64;
            let std_dev = variance.sqrt();
            let width_pct = (2.0 * BB_STD_DEV * std_dev) / middle;

            // Compute rolling mean and std of BBW
            let start = if i >= lookback { i - lookback } else { 0 };
            let bbw_window: Vec<f64> = closes[start..=i]
                .windows(BB_PERIOD)
                .filter_map(|w| {
                    let m = w.iter().sum::<f64>() / w.len() as f64;
                    let v = w.iter().map(|p| (p - m).powi(2)).sum::<f64>() / w.len() as f64;
                    let s = v.sqrt();
                    Some((2.0 * BB_STD_DEV * s) / m)
                })
                .collect();

            if bbw_window.len() < 2 {
                results.push(0.0);
                continue;
            }

            let mean = bbw_window.iter().sum::<f64>() / bbw_window.len() as f64;
            let var: f64 = bbw_window.iter()
                .map(|v| (v - mean).powi(2))
                .sum::<f64>() / bbw_window.len() as f64;
            let std = var.sqrt();

            let zscore = if std > 0.0 {
                ((width_pct - mean) / std) as f32
            } else {
                0.0
            };

            results.push(zscore);
        }

        results
    }

    /// Get current multi-timeframe state
    pub fn get_mtf_state(&self) -> Option<BbwZscoreState> {
        if self.bbw_history_5m.is_empty() || 
           self.bbw_history_15m.is_empty() || 
           self.bbw_history_1h.is_empty() {
            return None;
        }

        let compute_zscore = |history: &[f64], mean: f64, std: f64| -> f32 {
            if history.is_empty() || std == 0.0 {
                return 0.0;
            }
            let latest = *history.last()?;
            ((latest - mean) / std) as f32
        };

        Some(BbwZscoreState {
            bbw_5m: self.bbw_history_5m.last().copied().unwrap_or(0.0) as f32,
            zscore_5m: compute_zscore(&self.bbw_history_5m, self.mean_5m, self.std_5m),
            bbw_15m: self.bbw_history_15m.last().copied().unwrap_or(0.0) as f32,
            zscore_15m: compute_zscore(&self.bbw_history_15m, self.mean_15m, self.std_15m),
            bbw_1h: self.bbw_history_1h.last().copied().unwrap_or(0.0) as f32,
            zscore_1h: compute_zscore(&self.bbw_history_1h, self.mean_1h, self.std_1h),
        })
    }

    /// Check if MTF alignment indicates expansion regime
    pub fn is_expansion_regime(&self) -> bool {
        if let Some(state) = self.get_mtf_state() {
            // All timeframes showing above-average BBW
            state.zscore_5m > BBW_Z_HIGH && 
            state.zscore_15m > BBW_Z_HIGH
        } else {
            false
        }
    }

    /// Check if MTF alignment indicates contraction regime
    pub fn is_contraction_regime(&self) -> bool {
        if let Some(state) = self.get_mtf_state() {
            // All timeframes showing below-average BBW
            state.zscore_5m < BBW_Z_LOW && 
            state.zscore_15m < BBW_Z_LOW
        } else {
            false
        }
    }
}

impl Default for BbwZscoreEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Timeframe enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timeframe {
    M5,
    M15,
    H1,
}
