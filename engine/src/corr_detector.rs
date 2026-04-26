//! Dynamic Correlation Detector for BTC/ETH baseline routing
//! Uses correct log returns on prices, not "returns of returns"

use nautilus_models::bar::Bar;
use pyo3::prelude::*;
use std::collections::VecDeque;

const CORR_WINDOW: usize = 24; // 24 hours for daily correlation

#[pyclass]
pub struct CorrelationDetector {
    btc_prices: VecDeque<f64>,
    eth_prices: VecDeque<f64>,
    #[pyo3(get)]
    pub current_correlation: f64,
}

#[pymethods]
impl CorrelationDetector {
    #[new]
    fn new() -> Self {
        Self {
            btc_prices: VecDeque::with_capacity(CORR_WINDOW + 1),
            eth_prices: VecDeque::with_capacity(CORR_WINDOW + 1),
            current_correlation: 0.0,
        }
    }

    /// Update with BTC and ETH bars (must be same timestamp)
    fn update(&mut self, btc_bar: &Bar, eth_bar: &Bar) {
        self.btc_prices.push_back(btc_bar.close.as_f64());
        self.eth_prices.push_back(eth_bar.close.as_f64());

        if self.btc_prices.len() > CORR_WINDOW + 1 {
            self.btc_prices.pop_front();
        }
        if self.eth_prices.len() > CORR_WINDOW + 1 {
            self.eth_prices.pop_front();
        }

        if self.btc_prices.len() >= CORR_WINDOW + 1 {
            self.current_correlation = compute_correlation(&self.btc_prices, &self.eth_prices);
        }
    }

    /// Get correlation regime for routing decisions
    fn get_regime(&self) -> Option<&str> {
        if self.btc_prices.len() < CORR_WINDOW + 1 {
            return None;
        }

        Some(if self.current_correlation > 0.8 {
            "high_positive"
        } else if self.current_correlation > 0.5 {
            "low_positive"
        } else if self.current_correlation > -0.5 {
            "neutral"
        } else {
            "negative"
        })
    }

    /// Should we use BTC as baseline? (high correlation regime)
    fn should_use_btc_baseline(&self) -> bool {
        self.current_correlation > 0.8
    }
}

/// Compute Pearson correlation of log returns
fn compute_correlation(btc_prices: &VecDeque<f64>, eth_prices: &VecDeque<f64>) -> f64 {
    if btc_prices.len() != eth_prices.len() || btc_prices.len() < 2 {
        return 0.0;
    }

    // Compute log returns: ln(current / previous)
    let mut btc_returns = Vec::with_capacity(btc_prices.len() - 1);
    let mut eth_returns = Vec::with_capacity(eth_prices.len() - 1);

    for i in 1..btc_prices.len() {
        let btc_ret = (btc_prices[i] / btc_prices[i - 1]).ln();
        let eth_ret = (eth_prices[i] / eth_prices[i - 1]).ln();
        btc_returns.push(btc_ret);
        eth_returns.push(eth_ret);
    }

    let n = btc_returns.len() as f64;
    if n == 0.0 {
        return 0.0;
    }

    // Means
    let btc_mean: f64 = btc_returns.iter().sum::<f64>() / n;
    let eth_mean: f64 = eth_returns.iter().sum::<f64>() / n;

    // Covariance and standard deviations
    let mut covariance = 0.0;
    let mut btc_var = 0.0;
    let mut eth_var = 0.0;

    for i in 0..btc_returns.len() {
        let btc_diff = btc_returns[i] - btc_mean;
        let eth_diff = eth_returns[i] - eth_mean;
        covariance += btc_diff * eth_diff;
        btc_var += btc_diff.powi(2);
        eth_var += eth_diff.powi(2);
    }

    covariance /= n;
    btc_var /= n;
    eth_var /= n;

    let btc_std = btc_var.sqrt();
    let eth_std = eth_var.sqrt();

    if btc_std == 0.0 || eth_std == 0.0 {
        return 0.0;
    }

    covariance / (btc_std * eth_std)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_perfect_positive_correlation() {
        let mut btc = VecDeque::new();
        let mut eth = VecDeque::new();
        
        // Perfect positive correlation: both move identically
        for i in 1..26 {
            btc.push_back(100.0 * i as f64);
            eth.push_back(10.0 * i as f64);
        }

        let corr = compute_correlation(&btc, &eth);
        assert!((corr - 1.0).abs() < 0.01); // Should be ~1.0
    }

    #[test]
    fn test_perfect_negative_correlation() {
        let mut btc = VecDeque::new();
        let mut eth = VecDeque::new();
        
        // Perfect negative correlation
        for i in 1..26 {
            btc.push_back(100.0 * i as f64);
            eth.push_back(100.0 * (26 - i) as f64);
        }

        let corr = compute_correlation(&btc, &eth);
        assert!(corr < -0.9); // Should be strongly negative
    }

    #[test]
    fn test_detector_update() {
        let mut detector = CorrelationDetector::new();
        assert_eq!(detector.current_correlation, 0.0);
        
        // Need CORR_WINDOW + 1 updates to compute
        for i in 1..26 {
            // Mock bars - in real usage these come from Nautilus
            let btc_close = 50000.0 * (i as f64 / 25.0);
            let eth_close = 3000.0 * (i as f64 / 25.0);
            
            // Simulate update (would need actual Bar objects in production)
            detector.btc_prices.push_back(btc_close);
            detector.eth_prices.push_back(eth_close);
        }
        
        detector.current_correlation = compute_correlation(
            &detector.btc_prices, 
            &detector.eth_prices
        );
        
        assert_ne!(detector.current_correlation, 0.0);
    }
}
