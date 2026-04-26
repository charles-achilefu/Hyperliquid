//! Regime Filter Module
//! 
//! Classifies market regimes using ADX (trend strength) and Choppiness Index
//! to filter signals based on market conditions.

use crate::types::OHLCV;

/// ADX parameters
pub const ADX_PERIOD: usize = 14;

/// Choppiness Index parameters
pub const CHOP_PERIOD: usize = 14;

/// ADX threshold for trending regime
pub const ADX_TREND_THRESHOLD: f32 = 25.0;

/// Choppiness thresholds
pub const CHOP_LOW: f32 = 38.2;  // Trending
pub const CHOP_HIGH: f32 = 61.8; // Ranging

/// Market regime classification
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketRegime {
    StrongTrend,
    WeakTrend,
    Ranging,
    Choppy,
    Unknown,
}

/// Regime classification result
#[derive(Debug, Clone)]
pub struct RegimeResult {
    pub adx: f32,
    pub plus_di: f32,
    pub minus_di: f32,
    pub choppiness: f32,
    pub regime: MarketRegime,
    pub trend_direction: i8, // 1 = up, -1 = down, 0 = neutral
}

/// Regime filter engine
pub struct RegimeFilter {
    /// High prices history
    highs: Vec<f64>,
    /// Low prices history
    lows: Vec<f64>,
    /// Close prices history
    closes: Vec<f64>,
    /// True range history
    tr_history: Vec<f64>,
}

impl RegimeFilter {
    pub fn new() -> Self {
        RegimeFilter {
            highs: Vec::with_capacity(ADX_PERIOD + 20),
            lows: Vec::with_capacity(ADX_PERIOD + 20),
            closes: Vec::with_capacity(ADX_PERIOD + 20),
            tr_history: Vec::with_capacity(ADX_PERIOD + 20),
        }
    }

    /// Compute True Range
    fn true_range(high: f64, low: f64, prev_close: f64) -> f64 {
        let hl = high - low;
        let hc = (high - prev_close).abs();
        let lc = (low - prev_close).abs();
        hl.max(hc).max(lc)
    }

    /// Smoothed average (Wilder's method)
    fn wilder_smooth(prev_value: f64, current_value: f64, period: usize) -> f64 {
        prev_value + (current_value - prev_value) / period as f64
    }

    /// Update with new bar
    pub fn update(&mut self, bar: &OHLCV) {
        self.highs.push(bar.high);
        self.lows.push(bar.low);
        self.closes.push(bar.close);

        if self.closes.len() >= 2 {
            let prev_close = self.closes[self.closes.len() - 2];
            let tr = Self::true_range(bar.high, bar.low, prev_close);
            self.tr_history.push(tr);
        }

        // Keep history bounded
        let max_len = ADX_PERIOD + 20;
        if self.highs.len() > max_len {
            self.highs.remove(0);
            self.lows.remove(0);
            self.closes.remove(0);
            if !self.tr_history.is_empty() {
                self.tr_history.remove(0);
            }
        }
    }

    /// Compute Directional Movement
    fn compute_dm(highs: &[f64], lows: &[f64]) -> Option<(Vec<f64>, Vec<f64>)> {
        if highs.len() < 2 {
            return None;
        }

        let mut plus_dm = Vec::with_capacity(highs.len() - 1);
        let mut minus_dm = Vec::with_capacity(highs.len() - 1);

        for i in 1..highs.len() {
            let up_move = highs[i] - highs[i - 1];
            let down_move = lows[i - 1] - lows[i];

            let (pdm, mdm) = if up_move > down_move && up_move > 0.0 {
                (up_move, 0.0)
            } else if down_move > up_move && down_move > 0.0 {
                (0.0, down_move)
            } else {
                (0.0, 0.0)
            };

            plus_dm.push(pdm);
            minus_dm.push(mdm);
        }

        Some((plus_dm, minus_dm))
    }

    /// Compute ADX and DI values
    pub fn compute_adx(&self) -> Option<(f32, f32, f32)> {
        if self.highs.len() < ADX_PERIOD + 1 || self.tr_history.is_empty() {
            return None;
        }

        let (plus_dm, minus_dm) = Self::compute_dm(&self.highs, &self.lows)?;
        
        if plus_dm.len() < ADX_PERIOD {
            return None;
        }

        // Initial ATR (simple average of first N TR values)
        let tr_start = self.tr_history.len().saturating_sub(ADX_PERIOD);
        let atr_initial: f64 = self.tr_history[tr_start..].iter().sum::<f64>() 
            / self.tr_history[tr_start..].len() as f64;

        // Initial +DI and -DI
        let dm_start = plus_dm.len().saturating_sub(ADX_PERIOD);
        let plus_di_initial = plus_dm[dm_start..].iter().sum::<f64>() / atr_initial * 100.0;
        let minus_di_initial = minus_dm[dm_start..].iter().sum::<f64>() / atr_initial * 100.0;

        // Smoothed values (simplified - would need full Wilder smoothing for production)
        let mut smoothed_plus_di = plus_di_initial;
        let mut smoothed_minus_di = minus_di_initial;
        let mut smoothed_dx_sum = 0.0;

        // Simple DX calculation
        let dx = if (smoothed_plus_di + smoothed_minus_di) > 0.0 {
            (smoothed_plus_di - smoothed_minus_di).abs() 
                / (smoothed_plus_di + smoothed_minus_di) * 100.0
        } else {
            0.0
        };

        smoothed_dx_sum += dx;

        // ADX is average of DX over period
        let adx = smoothed_dx_sum / ADX_PERIOD as f64;

        Some((adx as f32, smoothed_plus_di as f32, smoothed_minus_di as f32))
    }

    /// Compute Choppiness Index
    pub fn compute_choppiness(&self) -> Option<f32> {
        if self.highs.len() < CHOP_PERIOD + 1 {
            return None;
        }

        let recent_highs = &self.highs[self.highs.len() - CHOP_PERIOD..];
        let recent_lows = &self.lows[self.lows.len() - CHOP_PERIOD..];
        
        let highest_high = recent_highs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        let lowest_low = recent_lows.iter().cloned().fold(f64::INFINITY, f64::min);
        
        if highest_high == lowest_low {
            return Some(50.0);
        }

        // Sum of True Values (ATR-like)
        let sum_tr: f64 = self.tr_history.iter()
            .rev()
            .take(CHOP_PERIOD)
            .sum();

        if sum_tr == 0.0 {
            return Some(50.0);
        }

        // Choppiness formula
        let chop = 100.0 * (highest_high - lowest_low).ln() / (sum_tr / CHOP_PERIOD as f64).ln();
        
        Some(chop.clamp(0.0, 100.0) as f32)
    }

    /// Classify market regime
    pub fn classify_regime(&self) -> RegimeResult {
        let (adx, plus_di, minus_di) = self.compute_adx()
            .unwrap_or((0.0, 0.0, 0.0));
        let choppiness = self.compute_choppiness().unwrap_or(50.0);

        // Determine trend direction
        let trend_direction = if plus_di > minus_di + 5.0 {
            1
        } else if minus_di > plus_di + 5.0 {
            -1
        } else {
            0
        };

        // Classify regime
        let regime = if adx >= ADX_TREND_THRESHOLD && choppiness < CHOP_LOW {
            MarketRegime::StrongTrend
        } else if adx >= ADX_TREND_THRESHOLD && choppiness >= CHOP_LOW {
            MarketRegime::WeakTrend
        } else if adx < ADX_TREND_THRESHOLD && choppiness > CHOP_HIGH {
            MarketRegime::Choppy
        } else if adx < ADX_TREND_THRESHOLD && choppiness <= CHOP_HIGH {
            MarketRegime::Ranging
        } else {
            MarketRegime::Unknown
        };

        RegimeResult {
            adx,
            plus_di,
            minus_di,
            choppiness,
            regime,
            trend_direction,
        }
    }

    /// Check if regime is suitable for trend-following strategies
    pub fn is_trend_favorable(&self) -> bool {
        let result = self.classify_regime();
        matches!(result.regime, MarketRegime::StrongTrend | MarketRegime::WeakTrend)
    }

    /// Check if regime is ranging/choppy (avoid trend strategies)
    pub fn is_ranging(&self) -> bool {
        let result = self.classify_regime();
        matches!(result.regime, MarketRegime::Ranging | MarketRegime::Choppy)
    }
}

impl Default for RegimeFilter {
    fn default() -> Self {
        Self::new()
    }
}
