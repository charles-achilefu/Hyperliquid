//! Regime Filter using ADX and Choppiness Index
//! Uses NautilusTrader's native indicators where available

use nautilus_models::bar::Bar;
use pyo3::prelude::*;
use std::collections::VecDeque;

const ADX_PERIOD: usize = 14;
const CHOP_PERIOD: usize = 14;

#[pyclass]
pub struct RegimeFilter {
    highs: VecDeque<f64>,
    lows: VecDeque<f64>,
    closes: VecDeque<f64>,
    #[pyo3(get)]
    pub adx: f64,
    #[pyo3(get)]
    pub chop: f64,
}

#[pymethods]
impl RegimeFilter {
    #[new]
    fn new() -> Self {
        Self {
            highs: VecDeque::with_capacity(ADX_PERIOD + 1),
            lows: VecDeque::with_capacity(ADX_PERIOD + 1),
            closes: VecDeque::with_capacity(ADX_PERIOD + 1),
            adx: 0.0,
            chop: 0.0,
        }
    }

    fn update(&mut self, bar: &Bar) {
        self.highs.push_back(bar.high.as_f64());
        self.lows.push_back(bar.low.as_f64());
        self.closes.push_back(bar.close.as_f64());

        if self.highs.len() > ADX_PERIOD + 1 {
            self.highs.pop_front();
            self.lows.pop_front();
            self.closes.pop_front();
        }

        if self.highs.len() >= ADX_PERIOD + 1 {
            self.adx = compute_adx(&self.highs, &self.lows, &self.closes);
            self.chop = compute_choppiness(&self.highs, &self.lows, &self.closes);
        }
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

fn compute_adx(highs: &VecDeque<f64>, lows: &VecDeque<f64>, closes: &VecDeque<f64>) -> f64 {
    if highs.len() < ADX_PERIOD + 1 {
        return 0.0;
    }

    let mut plus_dm = 0.0;
    let mut minus_dm = 0.0;
    let mut tr_sum = 0.0;

    for i in 1..highs.len() {
        let high_move = highs[i] - highs[i - 1];
        let low_move = lows[i - 1] - lows[i];

        let plus = if high_move > low_move && high_move > 0.0 { high_move } else { 0.0 };
        let minus = if low_move > high_move && low_move > 0.0 { low_move } else { 0.0 };

        plus_dm += plus;
        minus_dm += minus;

        let tr = highs[i] - lows[i];
        tr_sum += tr;
    }

    let plus_di = 100.0 * plus_dm / tr_sum;
    let minus_di = 100.0 * minus_dm / tr_sum;
    let dx = 100.0 * (plus_di - minus_di).abs() / (plus_di + minus_di);
    
    // Simplified ADX (single period instead of smoothed)
    dx
}

fn compute_choppiness(highs: &VecDeque<f64>, lows: &VecDeque<f64>, closes: &VecDeque<f64>) -> f64 {
    if highs.len() < CHOP_PERIOD {
        return 0.0;
    }

    let highest_high = highs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let lowest_low = lows.iter().cloned().fold(f64::INFINITY, f64::min);
    
    let atr_sum: f64 = highs.iter().zip(lows.iter()).map(|(h, l)| h - l).sum();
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

        let adx = compute_adx(&highs, &lows, &closes);
        assert!(adx > 0.0);
    }
}
