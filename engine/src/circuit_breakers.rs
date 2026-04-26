//! Circuit Breaker Module
//! 
//! Implements safety mechanisms to pause trading under adverse conditions.

use crate::types::{BreakReason, TradingState};

/// Default circuit breaker configuration
pub struct CircuitBreakerConfig {
    /// Maximum consecutive losses before pause
    pub max_consecutive_losses: u8,
    /// Maximum 24h drawdown percentage
    pub max_drawdown_24h_pct: f64,
    /// Correlation break threshold
    pub correlation_break_threshold: f64,
    /// Liquidity drop threshold
    pub liquidity_drop_threshold: f64,
    /// Extreme funding rate threshold
    pub funding_extreme_threshold: f64,
    /// Brier score threshold for ML pause
    pub brier_score_threshold: f32,
    /// KL divergence threshold for drift pause
    pub kl_divergence_threshold: f32,
}

impl Default for CircuitBreakerConfig {
    fn default() -> Self {
        CircuitBreakerConfig {
            max_consecutive_losses: 4,
            max_drawdown_24h_pct: 0.06,
            correlation_break_threshold: 0.70,
            liquidity_drop_threshold: 0.40,
            funding_extreme_threshold: 0.001,
            brier_score_threshold: 0.22,
            kl_divergence_threshold: 0.15,
        }
    }
}

/// Circuit breaker state
#[derive(Debug, Clone)]
pub struct CircuitBreakerState {
    /// Whether trading is currently paused
    pub is_paused: bool,
    /// Reason for pause (if any)
    pub pause_reason: Option<BreakReason>,
    /// Pause start timestamp
    pub pause_start: Option<i64>,
    /// Consecutive loss count
    pub consecutive_losses: u8,
    /// Current drawdown
    pub drawdown_24h: f64,
}

impl Default for CircuitBreakerState {
    fn default() -> Self {
        CircuitBreakerState {
            is_paused: false,
            pause_reason: None,
            pause_start: None,
            consecutive_losses: 0,
            drawdown_24h: 0.0,
        }
    }
}

/// Circuit Breaker engine
pub struct CircuitBreaker {
    config: CircuitBreakerConfig,
    state: CircuitBreakerState,
    /// Peak equity for drawdown calculation
    peak_equity: f64,
    /// Current equity
    current_equity: f64,
}

impl CircuitBreaker {
    pub fn new() -> Self {
        CircuitBreaker {
            config: CircuitBreakerConfig::default(),
            state: CircuitBreakerState::default(),
            peak_equity: 10000.0,
            current_equity: 10000.0,
        }
    }

    pub fn with_config(config: CircuitBreakerConfig) -> Self {
        CircuitBreaker {
            config,
            state: CircuitBreakerState::default(),
            peak_equity: 10000.0,
            current_equity: 10000.0,
        }
    }

    /// Update equity and check drawdown
    pub fn update_equity(&mut self, equity: f64) {
        self.current_equity = equity;
        
        // Update peak
        if equity > self.peak_equity {
            self.peak_equity = equity;
        }

        // Calculate drawdown
        if self.peak_equity > 0.0 {
            self.state.drawdown_24h = (self.peak_equity - equity) / self.peak_equity;
        }
    }

    /// Record a losing trade
    pub fn record_loss(&mut self) {
        self.state.consecutive_losses += 1;
    }

    /// Record a winning trade (reset loss counter)
    pub fn record_win(&mut self) {
        self.state.consecutive_losses = 0;
    }

    /// Check all circuit breaker conditions
    pub fn check_circuit_breakers(&self, trading_state: &TradingState) -> Option<BreakReason> {
        // Check consecutive losses
        if trading_state.consecutive_losses >= self.config.max_consecutive_losses {
            return Some(BreakReason::LossStreak);
        }

        // Check drawdown
        if trading_state.drawdown_24h >= self.config.max_drawdown_24h_pct {
            return Some(BreakReason::MaxDrawdown);
        }

        // Check correlation break
        if trading_state.btc_correlation_1h < self.config.correlation_break_threshold {
            return Some(BreakReason::CorrelationBreak);
        }

        // Check liquidity drop
        if trading_state.liquidity_ratio < self.config.liquidity_drop_threshold {
            return Some(BreakReason::LiquidityDrop);
        }

        // Check extreme funding
        if trading_state.funding_rate.abs() >= self.config.funding_extreme_threshold {
            return Some(BreakReason::FundingExtreme);
        }

        None
    }

    /// Check ML calibration status
    pub fn check_ml_calibration(&self, brier_score: f32) -> bool {
        brier_score > self.config.brier_score_threshold
    }

    /// Check drift detection
    pub fn check_drift(&self, kl_divergence: f32) -> bool {
        kl_divergence > self.config.kl_divergence_threshold
    }

    /// Attempt to allow a trade (returns true if allowed)
    pub fn allow_trade(&mut self, trading_state: &TradingState) -> bool {
        // If already paused, check if we should resume
        if self.state.is_paused {
            return false;
        }

        // Check all conditions
        if let Some(reason) = self.check_circuit_breakers(trading_state) {
            self.pause(reason);
            return false;
        }

        true
    }

    /// Pause trading
    pub fn pause(&mut self, reason: BreakReason) {
        self.state.is_paused = true;
        self.state.pause_reason = Some(reason.clone());
        self.state.pause_start = Some(chrono::Utc::now().timestamp());
        
        log::warn!("Circuit breaker triggered: {:?}", reason);
    }

    /// Resume trading (manual override)
    pub fn resume(&mut self) {
        self.state.is_paused = false;
        self.state.pause_reason = None;
        self.state.pause_start = None;
        self.state.consecutive_losses = 0;
        
        log::info!("Circuit breaker reset - trading resumed");
    }

    /// Get time since pause started (in seconds)
    pub fn pause_duration(&self) -> Option<i64> {
        if let Some(start) = self.state.pause_start {
            Some(chrono::Utc::now().timestamp() - start)
        } else {
            None
        }
    }

    /// Check if auto-resume conditions are met
    pub fn should_auto_resume(&self) -> bool {
        if !self.state.is_paused {
            return true;
        }

        // Auto-resume after 1 hour for loss streak
        if let Some(ref reason) = self.state.pause_reason {
            if matches!(reason, BreakReason::LossStreak) {
                if let Some(duration) = self.pause_duration() {
                    return duration >= 3600; // 1 hour
                }
            }
        }

        false
    }

    /// Get current state
    pub fn get_state(&self) -> &CircuitBreakerState {
        &self.state
    }

    /// Get configuration
    pub fn get_config(&self) -> &CircuitBreakerConfig {
        &self.config
    }

    /// Reset all state
    pub fn reset(&mut self) {
        self.state = CircuitBreakerState::default();
        self.peak_equity = self.current_equity;
    }
}

impl Default for CircuitBreaker {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_loss_streak_breaker() {
        let mut breaker = CircuitBreaker::new();
        let mut state = TradingState::default();

        // Simulate 4 consecutive losses
        state.consecutive_losses = 4;
        
        assert!(!breaker.allow_trade(&state));
        assert!(breaker.get_state().is_paused);
    }

    #[test]
    fn test_drawdown_breaker() {
        let mut breaker = CircuitBreaker::new();
        let mut state = TradingState::default();

        // Set large drawdown
        state.drawdown_24h = 0.07;
        
        assert!(!breaker.allow_trade(&state));
        assert_eq!(
            breaker.get_state().pause_reason,
            Some(BreakReason::MaxDrawdown)
        );
    }
}
