//! Correlation Detector Module
//! 
//! Dynamically detects correlation regimes between assets (e.g., BTC/ETH)
//! with hysteresis to avoid frequent regime switching.

use std::collections::VecDeque;

/// Correlation lookback periods
pub const CORR_LOOKBACK_SHORT: usize = 20;  // ~100 minutes for 5m bars
pub const CORR_LOOKBACK_LONG: usize = 60;   // ~5 hours for 5m bars

/// Correlation thresholds
pub const CORR_STRONG: f64 = 0.85;
pub const CORR_WEAK: f64 = 0.50;
pub const CORR_DECOUPLING: f64 = 0.30;

/// Hysteresis threshold to prevent frequent switching
pub const HYSTERESIS_THRESHOLD: f64 = 0.05;

/// Correlation regime classification
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorrelationRegime {
    /// Strong positive correlation (>0.85)
    StrongCoupled,
    /// Moderate correlation (0.50-0.85)
    WeakCoupled,
    /// Transitioning from strong to weak or vice versa
    Decoupling,
    /// Very low correlation (<0.30) - idiosyncratic movement
    Idiosyncratic,
    /// In transition state due to hysteresis
    Transitioning,
}

/// Correlation detection result
#[derive(Debug, Clone)]
pub struct CorrelationResult {
    pub short_corr: f64,
    pub long_corr: f64,
    pub regime: CorrelationRegime,
    pub stability_score: f32,
    pub baseline_recommended: bool,
}

/// Dynamic correlation detector with hysteresis
pub struct CorrelationDetector {
    /// Rolling returns for asset A (e.g., ETH)
    returns_a: VecDeque<f64>,
    /// Rolling returns for asset B (e.g., BTC)
    returns_b: VecDeque<f64>,
    /// Previous regime (for hysteresis)
    previous_regime: CorrelationRegime,
    /// Stability counter
    stability_count: u32,
}

impl CorrelationDetector {
    pub fn new() -> Self {
        CorrelationDetector {
            returns_a: VecDeque::with_capacity(CORR_LOOKBACK_LONG + 20),
            returns_b: VecDeque::with_capacity(CORR_LOOKBACK_LONG + 20),
            previous_regime: CorrelationRegime::Transitioning,
            stability_count: 0,
        }
    }

    /// Add new price data point
    pub fn update(&mut self, price_a: f64, price_b: f64) {
        // Compute log returns
        if !self.returns_a.is_empty() && !self.returns_b.is_empty() {
            let prev_a = *self.returns_a.back().unwrap_or(&0.0);
            let prev_b = *self.returns_b.back().unwrap_or(&0.0);
            
            // For first entry, store price directly
            if prev_a == 0.0 && prev_b == 0.0 {
                self.returns_a.push_back(price_a);
                self.returns_b.push_back(price_b);
            } else {
                // Compute return as price ratio (simplified)
                let ret_a = (price_a / prev_a - 1.0) * 100.0;
                let ret_b = (price_b / prev_b - 1.0) * 100.0;
                self.returns_a.push_back(ret_a);
                self.returns_b.push_back(ret_b);
            }
        } else {
            self.returns_a.push_back(price_a);
            self.returns_b.push_back(price_b);
        }

        // Keep bounded
        while self.returns_a.len() > CORR_LOOKBACK_LONG + 20 {
            self.returns_a.pop_front();
            self.returns_b.pop_front();
        }
    }

    /// Compute Pearson correlation coefficient
    fn compute_correlation(values_a: &[f64], values_b: &[f64]) -> Option<f64> {
        if values_a.len() < 10 || values_a.len() != values_b.len() {
            return None;
        }

        let n = values_a.len() as f64;
        
        let sum_a: f64 = values_a.iter().sum();
        let sum_b: f64 = values_b.iter().sum();
        let mean_a = sum_a / n;
        let mean_b = sum_b / n;

        let mut cov = 0.0;
        let mut var_a = 0.0;
        let mut var_b = 0.0;

        for i in 0..values_a.len() {
            let diff_a = values_a[i] - mean_a;
            let diff_b = values_b[i] - mean_b;
            cov += diff_a * diff_b;
            var_a += diff_a * diff_a;
            var_b += diff_b * diff_b;
        }

        let denominator = (var_a * var_b).sqrt();
        if denominator < 1e-10 {
            return Some(0.0);
        }

        Some(cov / denominator)
    }

    /// Compute current correlation metrics
    pub fn compute_correlations(&self) -> Option<(f64, f64)> {
        if self.returns_a.len() < CORR_LOOKBACK_SHORT {
            return None;
        }

        let short_a: Vec<f64> = self.returns_a.iter()
            .rev()
            .take(CORR_LOOKBACK_SHORT)
            .cloned()
            .collect();
        let short_b: Vec<f64> = self.returns_b.iter()
            .rev()
            .take(CORR_LOOKBACK_SHORT)
            .cloned()
            .collect();

        let long_a: Vec<f64> = self.returns_a.iter()
            .rev()
            .take(CORR_LOOKBACK_LONG)
            .cloned()
            .collect();
        let long_b: Vec<f64> = self.returns_b.iter()
            .rev()
            .take(CORR_LOOKBACK_LONG)
            .cloned()
            .collect();

        let short_corr = Self::compute_correlation(&short_a, &short_b)?;
        let long_corr = Self::compute_correlation(&long_a, &long_b)?;

        Some((short_corr, long_corr))
    }

    /// Classify correlation regime with hysteresis
    pub fn classify_regime(&mut self) -> CorrelationResult {
        let (short_corr, long_corr) = self.compute_correlations()
            .unwrap_or((0.0, 0.0));

        // Determine base regime without hysteresis
        let base_regime = if long_corr >= CORR_STRONG {
            CorrelationRegime::StrongCoupled
        } else if long_corr >= CORR_WEAK {
            CorrelationRegime::WeakCoupled
        } else if long_corr <= CORR_DECOUPLING {
            CorrelationRegime::Idiosyncratic
        } else {
            CorrelationRegime::Decoupling
        };

        // Apply hysteresis
        let regime = if self.previous_regime == CorrelationRegime::StrongCoupled {
            // Only switch away from StrongCoupled if correlation drops significantly
            if long_corr < CORR_STRONG - HYSTERESIS_THRESHOLD {
                base_regime
            } else {
                CorrelationRegime::StrongCoupled
            }
        } else if self.previous_regime == CorrelationRegime::Idiosyncratic {
            // Only switch away from Idiosyncratic if correlation rises significantly
            if long_corr > CORR_DECOUPLING + HYSTERESIS_THRESHOLD {
                base_regime
            } else {
                CorrelationRegime::Idiosyncratic
            }
        } else {
            base_regime
        };

        // Update stability
        if regime == self.previous_regime {
            self.stability_count += 1;
        } else {
            self.stability_count = 0;
            self.previous_regime = regime;
        }

        // Compute stability score (0-1)
        let stability_score = (self.stability_count as f32 / 20.0).min(1.0);

        // Recommend baseline trading if strongly coupled and stable
        let baseline_recommended = matches!(regime, CorrelationRegime::StrongCoupled | CorrelationRegime::WeakCoupled)
            && stability_score > 0.5;

        CorrelationResult {
            short_corr,
            long_corr,
            regime,
            stability_score,
            baseline_recommended,
        }
    }

    /// Get recommended baseline asset based on correlation
    pub fn get_baseline_recommendation(&mut self) -> Option<String> {
        let result = self.classify_regime();
        
        if result.baseline_recommended {
            // If strongly correlated, use the more liquid asset as baseline
            // This would typically be configured, but we'll default to BTC
            Some("BTC".to_string())
        } else {
            None
        }
    }

    /// Check if correlation is breaking (dropping below threshold)
    pub fn is_correlation_breaking(&self, threshold: f64) -> bool {
        if let Some((_, long_corr)) = self.compute_correlations() {
            long_corr < threshold
        } else {
            false
        }
    }

    /// Reset detector state
    pub fn reset(&mut self) {
        self.returns_a.clear();
        self.returns_b.clear();
        self.previous_regime = CorrelationRegime::Transitioning;
        self.stability_count = 0;
    }
}

impl Default for CorrelationDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_perfect_correlation() {
        let mut detector = CorrelationDetector::new();
        
        // Add perfectly correlated data
        for i in 0..100 {
            let price_a = 100.0 + i as f64;
            let price_b = 200.0 + 2.0 * i as f64;
            detector.update(price_a, price_b);
        }

        let result = detector.classify_regime();
        assert!(result.long_corr > 0.9);
    }
}
