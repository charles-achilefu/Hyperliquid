//! Regime Filter using ADX and Choppiness Index
//! Uses NautilusTrader's native indicators where available

use nautilus_models::bar::Bar;
use pyo3::prelude::*;
use std::collections::VecDeque;

const ADX_PERIOD: usize = 14;
const CHOP_PERIOD: usize = 14;
const EMA_FAST_PERIOD: usize = 9;
const EMA_SLOW_PERIOD: usize = 21;

#[pyclass]
pub struct RegimeFilter {
    highs: VecDeque<f64>,
    lows: VecDeque<f64>,
    closes: VecDeque<f64>,
    #[pyo3(get)]
    pub adx: f64,
    #[pyo3(get)]
    pub chop: f64,
    // State for Wilder's exponential smoothing
    plus_di_avg: f64,
    minus_di_avg: f64,
    tr_avg: f64,
    adx_smoothed: f64,
    prev_close: Option<f64>,
    // EMA state for trend direction
    ema_fast: Option<f64>,
    ema_slow: Option<f64>,
}

#[pymethods]
impl RegimeFilter {
    #[new]
    fn new() -> Self {
        Self {
            highs: VecDeque::with_capacity(ADX_PERIOD + 1),
            lows: VecDeque::with_capacity(ADX_PERIOD + 1),
            closes: VecDeque::with_capacity(EMA_SLOW_PERIOD + 1),
            adx: 0.0,
            chop: 0.0,
            plus_di_avg: 0.0,
            minus_di_avg: 0.0,
            tr_avg: 0.0,
            adx_smoothed: 0.0,
            prev_close: None,
            ema_fast: None,
            ema_slow: None,
        }
    }

    fn update(&mut self, bar: &Bar) {
        let high = bar.high.as_f64();
        let low = bar.low.as_f64();
        let close = bar.close.as_f64();
        
        self.highs.push_back(high);
        self.lows.push_back(low);
        self.closes.push_back(close);

        if self.highs.len() > ADX_PERIOD + 1 {
            self.highs.pop_front();
            self.lows.pop_front();
        }
        if self.closes.len() > EMA_SLOW_PERIOD + 1 {
            self.closes.pop_front();
        }

        // Store previous close for True Range calculation
        let prev_close = self.prev_close.unwrap_or(close);
        self.prev_close = Some(close);

        // Update EMAs for trend direction
        self.update_ema(close);

        if self.highs.len() >= ADX_PERIOD + 1 {
            self.adx = compute_adx_wilders(
                &self.highs, 
                &self.lows, 
                &self.closes,
                &mut self.plus_di_avg,
                &mut self.minus_di_avg,
                &mut self.tr_avg,
                &mut self.adx_smoothed,
            );
            self.chop = compute_choppiness(&self.highs, &self.lows, &self.closes, prev_close);
        }
    }

    /// Get trend direction based on EMA crossover
    /// Returns: 1.0 for uptrend, -1.0 for downtrend, 0.0 for no clear trend
    fn get_trend_direction(&self) -> f64 {
        match (self.ema_fast, self.ema_slow) {
            (Some(fast), Some(slow)) => {
                if fast > slow * 1.001 {  // 0.1% threshold to avoid noise
                    1.0
                } else if fast < slow * 0.999 {
                    -1.0
                } else {
                    0.0
                }
            }
            _ => 0.0,
        }
    }

    fn update_ema(&mut self, close: f64) {
        let fast_mult = 2.0 / (EMA_FAST_PERIOD as f64 + 1.0);
        let slow_mult = 2.0 / (EMA_SLOW_PERIOD as f64 + 1.0);

        self.ema_fast = Some(match self.ema_fast {
            Some(prev) => prev + (close - prev) * fast_mult,
            None => close,
        });

        self.ema_slow = Some(match self.ema_slow {
            Some(prev) => prev + (close - prev) * slow_mult,
            None => close,
        });
    }

    fn get_regime(&self) -> Option<&str> {
        if self.adx == 0.0 && self.chop == 0.0 {
            return None;
        }

        Some(if self.adx > 30.0 {
            "trending_strong"
        } else if self.adx > 20.0 {
            "trending_weak"
        } else if self.chop > 61.8 {
            "ranging"
        } else {
            "transitioning"
        })
    }

    fn is_trending(&self) -> bool {
        self.adx > 20.0
    }

    fn is_ranging(&self) -> bool {
        self.chop > 61.8
    }
}

/// Compute Wilder's ADX with proper exponential smoothing
/// Maintains state across calls for correct smoothing
fn compute_adx_wilders(
    highs: &VecDeque<f64>,
    lows: &VecDeque<f64>,
    closes: &VecDeque<f64>,
    plus_di_avg: &mut f64,
    minus_di_avg: &mut f64,
    tr_avg: &mut f64,
    adx_smoothed: &mut f64,
) -> f64 {
    if highs.len() < ADX_PERIOD + 1 {
        return 0.0;
    }

    // Calculate +DM, -DM, and TR for the most recent bar
    let i = highs.len() - 1;
    let high_move = highs[i] - highs[i - 1];
    let low_move = lows[i - 1] - lows[i];

    let plus_dm = if high_move > low_move && high_move > 0.0 { high_move } else { 0.0 };
    let minus_dm = if low_move > high_move && low_move > 0.0 { low_move } else { 0.0 };

    // True Range: max(H-L, |H-prev_close|, |L-prev_close|)
    let prev_close = closes[i - 1];
    let tr = (highs[i] - lows[i])
        .max((highs[i] - prev_close).abs())
        .max((lows[i] - prev_close).abs());

    // Initialize on first call
    if *tr_avg == 0.0 {
        // First TR is simple average of first ADX_PERIOD bars
        let mut tr_sum = 0.0;
        for j in 1..highs.len() {
            let prev_c = closes[j - 1];
            let tr_j = (highs[j] - lows[j])
                .max((highs[j] - prev_c).abs())
                .max((lows[j] - prev_c).abs());
            tr_sum += tr_j;
        }
        *tr_avg = tr_sum / ADX_PERIOD as f64;

        // Initialize +DI and -DI averages
        let mut plus_sum = 0.0;
        let mut minus_sum = 0.0;
        for j in 1..highs.len() {
            let h_move = highs[j] - highs[j - 1];
            let l_move = lows[j - 1] - lows[j];
            plus_sum += if h_move > l_move && h_move > 0.0 { h_move } else { 0.0 };
            minus_sum += if l_move > h_move && l_move > 0.0 { l_move } else { 0.0 };
        }
        *plus_di_avg = plus_sum / ADX_PERIOD as f64;
        *minus_di_avg = minus_sum / ADX_PERIOD as f64;
    }

    // Apply Wilder's exponential smoothing: new = (prev * (n-1) + current) / n
    *tr_avg = (*tr_avg * (ADX_PERIOD as f64 - 1.0) + tr) / ADX_PERIOD as f64;
    *plus_di_avg = (*plus_di_avg * (ADX_PERIOD as f64 - 1.0) + plus_dm) / ADX_PERIOD as f64;
    *minus_di_avg = (*minus_di_avg * (ADX_PERIOD as f64 - 1.0) + minus_dm) / ADX_PERIOD as f64;

    // Calculate +DI and -DI
    let plus_di = if *tr_avg > 0.0 { 100.0 * plus_di_avg / tr_avg } else { 0.0 };
    let minus_di = if *tr_avg > 0.0 { 100.0 * minus_di_avg / tr_avg } else { 0.0 };

    // Calculate DX
    let dx = if (plus_di + minus_di) > 0.0 {
        100.0 * (plus_di - minus_di).abs() / (plus_di + minus_di)
    } else {
        0.0
    };

    // Smooth ADX: ADX_t = (ADX_{t-1} * 13 + DX_t) / 14
    if *adx_smoothed == 0.0 {
        // Initialize with first DX value
        *adx_smoothed = dx;
    } else {
        *adx_smoothed = (*adx_smoothed * (ADX_PERIOD as f64 - 1.0) + dx) / ADX_PERIOD as f64;
    }

    *adx_smoothed
}

fn compute_choppiness(highs: &VecDeque<f64>, lows: &VecDeque<f64>, closes: &VecDeque<f64>, prev_close: f64) -> f64 {
    if highs.len() < CHOP_PERIOD {
        return 0.0;
    }

    let highest_high = highs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let lowest_low = lows.iter().cloned().fold(f64::INFINITY, f64::min);
    
    // Use True Range instead of High-Low range
    let atr_sum: f64 = highs.iter().zip(lows.iter()).zip(closes.iter())
        .enumerate()
        .map(|(i, ((h, l), c))| {
            let pc = if i > 0 { closes[i - 1] } else { prev_close };
            (*h - *l)
                .max((*h - pc).abs())
                .max((*l - pc).abs())
        })
        .sum();
    
    let net_move = (highest_high - lowest_low).abs();

    if net_move == 0.0 || atr_sum == 0.0 {
        return 100.0;
    }

    // CHOP = 100 * LOG10(SUM(ATR, n) / (Highest High - Lowest Low)) / LOG10(n)
    let ratio = atr_sum / net_move;
    100.0 * ratio.log10() / (CHOP_PERIOD as f64).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_adx_trending() {
        // Strong trend: consistently higher highs
        let mut highs = VecDeque::new();
        let mut lows = VecDeque::new();
        let mut closes = VecDeque::new();
        
        for i in 0..16 {
            highs.push_back(100.0 + i as f64 * 2.0);
            lows.push_back(95.0 + i as f64 * 2.0);
            closes.push_back(98.0 + i as f64 * 2.0);
        }

        let mut plus_di_avg = 0.0;
        let mut minus_di_avg = 0.0;
        let mut tr_avg = 0.0;
        let mut adx_smoothed = 0.0;
        let adx = compute_adx_wilders(&highs, &lows, &closes, &mut plus_di_avg, &mut minus_di_avg, &mut tr_avg, &mut adx_smoothed);
        assert!(adx > 0.0);
    }
}
