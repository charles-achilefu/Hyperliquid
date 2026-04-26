//! Position Sizing Module
//! 
//! Implements Kelly-ATR-Liquidity adaptive position sizing model.

use crate::types::{AssetProfile, SignalOutput};

/// Maximum position size as % of equity
pub const MAX_POSITION_PCT: f32 = 0.02; // 2%

/// Minimum position size as % of equity
pub const MIN_POSITION_PCT: f32 = 0.001; // 0.1%

/// Kelly criterion scaling factor (fractional Kelly)
pub const KELLY_SCALE: f32 = 0.25; // Quarter Kelly

/// ATR-based risk adjustment sensitivity
pub const ATR_RISK_SENSITIVITY: f32 = 2.0;

/// Liquidity score threshold for full sizing
pub const LIQUIDITY_THRESHOLD: f32 = 0.7;

/// Position sizing result
#[derive(Debug, Clone)]
pub struct PositionSizeResult {
    /// Recommended position size as % of equity
    pub size_pct: f32,
    /// Kelly-optimal size (before adjustments)
    pub kelly_size: f32,
    /// ATR adjustment factor
    pub atr_factor: f32,
    /// Liquidity adjustment factor
    pub liquidity_factor: f32,
    /// Confidence adjustment factor
    pub confidence_factor: f32,
}

/// Position sizer using Kelly-ATR-Liquidity model
pub struct PositionSizer {
    /// Current win rate estimate
    win_rate: f32,
    /// Average win/loss ratio
    win_loss_ratio: f32,
    /// Target volatility (annualized)
    target_volatility: f32,
    /// Recent trade outcomes for win rate estimation
    recent_outcomes: Vec<bool>, // true = win, false = loss
}

impl PositionSizer {
    pub fn new() -> Self {
        PositionSizer {
            win_rate: 0.5,
            win_loss_ratio: 1.5,
            target_volatility: 0.15,
            recent_outcomes: Vec::with_capacity(50),
        }
    }

    /// Record trade outcome for adaptive win rate estimation
    pub fn record_trade(&mut self, is_win: bool, pnl_ratio: f32) {
        self.recent_outcomes.push(is_win);
        
        // Keep last 50 trades
        if self.recent_outcomes.len() > 50 {
            self.recent_outcomes.remove(0);
        }

        // Update win rate if we have enough data
        if self.recent_outcomes.len() >= 10 {
            let wins = self.recent_outcomes.iter().filter(|&&w| w).count();
            self.win_rate = wins as f32 / self.recent_outcomes.len() as f32;
        }

        // Update win/loss ratio (simplified - would track actual PnL in production)
        if pnl_ratio > 0.0 {
            self.win_loss_ratio = pnl_ratio.max(0.5);
        }
    }

    /// Compute Kelly-optimal position size
    fn compute_kelly_size(&self) -> f32 {
        // Kelly formula: f* = (p * b - q) / b
        // where p = win probability, q = loss probability, b = win/loss ratio
        
        let p = self.win_rate;
        let q = 1.0 - p;
        let b = self.win_loss_ratio.max(0.5); // Prevent division issues

        let kelly = (p * b - q) / b;
        
        // Apply fractional Kelly and clamp
        (kelly * KELLY_SCALE).max(0.0).min(MAX_POSITION_PCT)
    }

    /// Compute ATR-based adjustment factor
    fn compute_atr_factor(&self, current_atr_pct: f32, avg_atr_pct: f32) -> f32 {
        if avg_atr_pct <= 0.0 {
            return 1.0;
        }

        // Reduce size when volatility is elevated
        let vol_ratio = current_atr_pct / avg_atr_pct;
        
        // Inverse relationship: higher vol = smaller size
        let factor = 1.0 / (1.0 + (vol_ratio - 1.0) * ATR_RISK_SENSITIVITY);
        
        factor.clamp(0.5, 1.5)
    }

    /// Compute liquidity-based adjustment factor
    fn compute_liquidity_factor(&self, profile: &AssetProfile) -> f32 {
        if profile.liquidity_score >= LIQUIDITY_THRESHOLD {
            1.0
        } else {
            // Scale down for illiquid assets
            profile.liquidity_score / LIQUIDITY_THRESHOLD
        }
    }

    /// Compute confidence-based adjustment
    fn compute_confidence_factor(&self, confidence: f32) -> f32 {
        // Linear scaling: full size at confidence=1.0, half at confidence=0.5
        confidence.clamp(0.5, 1.0)
    }

    /// Calculate optimal position size
    pub fn calculate_size(
        &mut self,
        profile: &AssetProfile,
        current_atr_pct: f32,
        confidence: f32,
    ) -> PositionSizeResult {
        // Base Kelly size
        let kelly_size = self.compute_kelly_size();

        // Adjustment factors
        let atr_factor = self.compute_atr_factor(current_atr_pct, profile.avg_atr_15m_pct as f32);
        let liquidity_factor = self.compute_liquidity_factor(profile);
        let confidence_factor = self.compute_confidence_factor(confidence);

        // Apply all adjustments
        let mut size_pct = kelly_size * atr_factor * liquidity_factor * confidence_factor;

        // Apply hard limits
        size_pct = size_pct.clamp(MIN_POSITION_PCT, MAX_POSITION_PCT);

        PositionSizeResult {
            size_pct,
            kelly_size,
            atr_factor,
            liquidity_factor,
            confidence_factor,
        }
    }

    /// Calculate stop loss based on ATR
    pub fn calculate_stop_loss(&self, entry_price: f64, atr: f64, direction: i8) -> f64 {
        let atr_multiple = 1.5; // 1.5x ATR stop
        let sl_distance = atr * atr_multiple;

        if direction > 0 {
            entry_price - sl_distance
        } else {
            entry_price + sl_distance
        }
    }

    /// Calculate take profit levels
    pub fn calculate_take_profits(
        &self,
        entry_price: f64,
        atr: f64,
        direction: i8,
    ) -> (f64, f64) {
        // TP1: 1.5% or 1x ATR
        let tp1_distance = (entry_price * 0.015).max(atr);
        
        // TP2: 3% or 2x ATR
        let tp2_distance = (entry_price * 0.03).max(2.0 * atr);

        if direction > 0 {
            (entry_price + tp1_distance, entry_price + tp2_distance)
        } else {
            (entry_price - tp1_distance, entry_price - tp2_distance)
        }
    }

    /// Get current win rate estimate
    pub fn get_win_rate(&self) -> f32 {
        self.win_rate
    }

    /// Reset statistics
    pub fn reset(&mut self) {
        self.win_rate = 0.5;
        self.win_loss_ratio = 1.5;
        self.recent_outcomes.clear();
    }
}

impl Default for PositionSizer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_position_sizing_basic() {
        let mut sizer = PositionSizer::new();
        let profile = AssetProfile {
            symbol: "ETH".to_string(),
            avg_atr_15m_pct: 0.02,
            avg_spread_bps: 5.0,
            liquidity_score: 0.8,
        };

        // Simulate some winning trades
        for _ in 0..20 {
            sizer.record_trade(true, 1.5);
        }

        let result = sizer.calculate_size(&profile, 0.02, 0.75);
        
        assert!(result.size_pct > MIN_POSITION_PCT);
        assert!(result.size_pct <= MAX_POSITION_PCT);
        assert!(result.liquidity_factor == 1.0); // High liquidity
    }

    #[test]
    fn test_low_liquidity_adjustment() {
        let mut sizer = PositionSizer::new();
        let profile = AssetProfile {
            symbol: "ALT".to_string(),
            avg_atr_15m_pct: 0.02,
            avg_spread_bps: 10.0,
            liquidity_score: 0.4,
        };

        let result = sizer.calculate_size(&profile, 0.02, 0.75);
        
        assert!(result.liquidity_factor < 1.0); // Reduced for low liquidity
    }
}
