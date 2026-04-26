//! BBW Z-Score Multi-Timeframe Engine using NautilusTrader Bars
//! 
//! Computes Bollinger Band Width (BBW) Z-scores across 5m, 15m, and 1H timeframes
//! using native Nautilus Bar types for seamless integration.

use nautilus_models::bar::Bar;
use pyo3::prelude::*;
use std::collections::VecDeque;

const BB_PERIOD: usize = 20;
const ZSCORE_WINDOW: usize = 100;

#[pyclass]
pub struct BbwZscoreEngine {
    #[pyo3(get)]
    pub bbw_5m: VecDeque<f64>,
    #[pyo3(get)]
    pub bbw_15m: VecDeque<f64>,
    #[pyo3(get)]
    pub bbw_1h: VecDeque<f64>,
    prices_5m: VecDeque<f64>,
    prices_15m: VecDeque<f64>,
    prices_1h: VecDeque<f64>,
}

#[pymethods]
impl BbwZscoreEngine {
    #[new]
    fn new() -> Self {
        Self {
            bbw_5m: VecDeque::with_capacity(ZSCORE_WINDOW),
            bbw_15m: VecDeque::with_capacity(ZSCORE_WINDOW),
            bbw_1h: VecDeque::with_capacity(ZSCORE_WINDOW),
            prices_5m: VecDeque::with_capacity(BB_PERIOD),
            prices_15m: VecDeque::with_capacity(BB_PERIOD),
            prices_1h: VecDeque::with_capacity(BB_PERIOD),
        }
    }

    /// Update with new Nautilus Bar
    fn update(&mut self, bar: &Bar, timeframe: &str) {
        let close = bar.close.as_f64();
        let prices = match timeframe {
            "5m" => &mut self.prices_5m,
            "15m" => &mut self.prices_15m,
            "1h" => &mut self.prices_1h,
            _ => return,
        };

        prices.push_back(close);
        if prices.len() > BB_PERIOD {
            prices.pop_front();
        }

        if prices.len() == BB_PERIOD {
            let bbw = compute_bbw(prices);
            let bbw_queue = match timeframe {
                "5m" => &mut self.bbw_5m,
                "15m" => &mut self.bbw_15m,
                "1h" => &mut self.bbw_1h,
                _ => return,
            };
            bbw_queue.push_back(bbw);
            if bbw_queue.len() > ZSCORE_WINDOW {
                bbw_queue.pop_front();
            }
        }
    }

    /// Compute multi-timeframe BBW Z-score
    fn get_mtf_zscore(&self) -> Option<f64> {
        if self.bbw_5m.len() < ZSCORE_WINDOW ||
           self.bbw_15m.len() < ZSCORE_WINDOW ||
           self.bbw_1h.len() < ZSCORE_WINDOW {
            return None;
        }

        let z_5m = compute_zscore(&self.bbw_5m);
        let z_15m = compute_zscore(&self.bbw_15m);
        let z_1h = compute_zscore(&self.bbw_1h);

        // Weighted average: higher timeframes get more weight
        Some(z_5m * 0.3 + z_15m * 0.3 + z_1h * 0.4)
    }

    /// Get current BBW percentile regime
    fn get_regime(&self) -> Option<&str> {
        let zscore = self.get_mtf_zscore()?;
        Some(if zscore > 2.0 {
            "extreme_high"
        } else if zscore > 1.0 {
            "high"
        } else if zscore < -2.0 {
            "extreme_low"
        } else if zscore < -1.0 {
            "low"
        } else {
            "normal"
        })
    }
}

fn compute_bbw(prices: &VecDeque<f64>) -> f64 {
    if prices.len() < BB_PERIOD {
        return 0.0;
    }

    let mean: f64 = prices.iter().sum::<f64>() / prices.len() as f64;
    // Use sample standard deviation (N-1) for financial convention
    let variance: f64 = prices.iter().map(|p| (p - mean).powi(2)).sum::<f64>() / (prices.len() - 1) as f64;
    let std_dev = variance.sqrt();

    // BBW = (Upper Band - Lower Band) / Middle Band
    // Upper = Mean + 2*StdDev, Lower = Mean - 2*StdDev
    // BBW = 4*StdDev / Mean
    if mean == 0.0 {
        return 0.0;
    }
    4.0 * std_dev / mean
}

fn compute_zscore(values: &VecDeque<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }

    let mean: f64 = values.iter().sum::<f64>() / values.len() as f64;
    // Use sample standard deviation (N-1) for consistency
    let n = values.len();
    let variance: f64 = if n > 1 {
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64
    } else {
        0.0
    };
    let std_dev = variance.sqrt();

    if std_dev == 0.0 {
        return 0.0;
    }

    let current = *values.back().unwrap();
    (current - mean) / std_dev
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bbw_computation() {
        let mut prices = VecDeque::new();
        for i in 0..20 {
            prices.push_back(100.0 + i as f64);
        }
        let bbw = compute_bbw(&prices);
        assert!(bbw > 0.0);
    }

    #[test]
    fn test_zscore_computation() {
        let mut values = VecDeque::new();
        for i in 0..100 {
            values.push_back(i as f64);
        }
        let z = compute_zscore(&values);
        // Last value (99) should be positive z-score
        assert!(z > 0.0);
    }
}
