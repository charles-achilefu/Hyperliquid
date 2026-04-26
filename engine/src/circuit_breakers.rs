//! Circuit Breakers: Safety mechanisms for live trading
//! Monitors loss streaks, drawdown, and correlation breaks

use pyo3::prelude::*;
use std::time::{SystemTime, UNIX_EPOCH, Duration};
use crate::types::CircuitBreakerStatus;

#[pyclass]
pub struct CircuitBreakerManager {
    #[pyo3(get, set)]
    pub max_loss_streak: u32,
    #[pyo3(get, set)]
    pub max_daily_drawdown: f64,
    #[pyo3(get, set)]
    pub max_correlation_break: f64,
    current_loss_streak: u32,
    daily_pnl: f64,
    starting_balance: f64,
    last_reset: u64,
    active_breaks: Vec<ActiveBreak>,
}

struct ActiveBreak {
    reason: String,
    triggered_at: u64,
    cooldown_ms: u64,
}

#[pymethods]
impl CircuitBreakerManager {
    #[new]
    fn new() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        Self {
            max_loss_streak: 5,
            max_daily_drawdown: 0.05, // 5% daily max
            max_correlation_break: 0.3, // Max allowed correlation shift
            current_loss_streak: 0,
            daily_pnl: 0.0,
            starting_balance: 100_000.0,
            last_reset: now,
            active_breaks: Vec::new(),
        }
    }

    /// Record a losing trade
    fn record_loss(&mut self, pnl: f64) -> PyResult<CircuitBreakerStatus> {
        if pnl >= 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "record_loss() should only be called for negative PnL"
            ));
        }

        self.current_loss_streak += 1;
        self.daily_pnl += pnl;

        // Check loss streak breaker
        if self.current_loss_streak >= self.max_loss_streak {
            return self.trigger_break(
                format!("Loss streak: {} consecutive losses", self.current_loss_streak),
                3600_000, // 1 hour cooldown
            );
        }

        // Check daily drawdown breaker
        let drawdown = -self.daily_pnl / self.starting_balance;
        if drawdown >= self.max_daily_drawdown {
            return self.trigger_break(
                format!("Daily drawdown: {:.2}% (max: {:.2}%)", drawdown * 100.0, self.max_daily_drawdown * 100.0),
                86400_000, // 24 hour cooldown
            );
        }

        Ok(CircuitBreakerStatus {
            is_active: false,
            reason: String::new(),
            triggered_at: 0,
            cooldown_remaining_ms: 0,
        })
    }

    /// Record a winning trade (resets loss streak)
    fn record_win(&mut self, pnl: f64) {
        if pnl > 0.0 {
            self.current_loss_streak = 0;
        }
        self.daily_pnl += pnl;
    }

    /// Check for correlation regime break
    fn check_correlation_break(&mut self, old_corr: f64, new_corr: f64) -> PyResult<CircuitBreakerStatus> {
        let shift = (old_corr - new_corr).abs();
        
        if shift > self.max_correlation_break {
            return self.trigger_break(
                format!("Correlation break: shift of {:.3} detected", shift),
                7200_000, // 2 hour cooldown
            );
        }

        Ok(CircuitBreakerStatus {
            is_active: false,
            reason: String::new(),
            triggered_at: 0,
            cooldown_remaining_ms: 0,
        })
    }

    /// Check if any circuit breaker is active
    fn is_active(&mut self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        // Evict expired breaks to prevent unbounded memory growth (GAP-CB)
        self.active_breaks.retain(|b| now - b.triggered_at < b.cooldown_ms);

        for brk in &self.active_breaks {
            let elapsed = now - brk.triggered_at;
            if elapsed < brk.cooldown_ms {
                return true;
            }
        }

        false
    }

    /// Get status of all circuit breakers
    fn get_status(&mut self) -> Vec<CircuitBreakerStatus> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        // Evict expired breaks to prevent unbounded memory growth (GAP-CB)
        self.active_breaks.retain(|b| now - b.triggered_at < b.cooldown_ms);

        self.active_breaks.iter().map(|brk| {
            let elapsed = now - brk.triggered_at;
            let remaining = if elapsed < brk.cooldown_ms {
                brk.cooldown_ms - elapsed
            } else {
                0
            };

            CircuitBreakerStatus {
                is_active: remaining > 0,
                reason: brk.reason.clone(),
                triggered_at: brk.triggered_at,
                cooldown_remaining_ms: remaining,
            }
        }).collect()
    }

    /// Reset daily counters (call at start of trading day)
    fn reset_daily(&mut self) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        self.daily_pnl = 0.0;
        self.last_reset = now;
        self.current_loss_streak = 0;
    }

    /// Set starting balance for drawdown calculations
    fn set_starting_balance(&mut self, balance: f64) {
        self.starting_balance = balance;
    }

    /// Manual override to clear all breaks (use with caution)
    fn clear_all_breaks(&mut self) {
        self.active_breaks.clear();
    }
}

impl CircuitBreakerManager {
    fn trigger_break(&mut self, reason: String, cooldown_ms: u64) -> PyResult<CircuitBreakerStatus> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;

        self.active_breaks.push(ActiveBreak {
            reason: reason.clone(),
            triggered_at: now,
            cooldown_ms,
        });

        Ok(CircuitBreakerStatus {
            is_active: true,
            reason,
            triggered_at: now,
            cooldown_remaining_ms: cooldown_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_loss_streak_breaker() {
        let mut manager = CircuitBreakerManager::new();
        manager.max_loss_streak = 3;

        // Record 2 losses - should not trigger
        let _ = manager.record_loss(-100.0);
        let _ = manager.record_loss(-100.0);
        assert!(!manager.is_active());

        // Record 3rd loss - should trigger
        let status = manager.record_loss(-100.0).unwrap();
        assert!(status.is_active);
        assert!(manager.is_active());
    }

    #[test]
    fn test_win_resets_streak() {
        let mut manager = CircuitBreakerManager::new();
        manager.max_loss_streak = 3;

        let _ = manager.record_loss(-100.0);
        let _ = manager.record_loss(-100.0);
        manager.record_win(200.0); // Reset streak
        let _ = manager.record_loss(-100.0);

        // Should still have streak of 1, not 4
        assert!(!manager.is_active());
    }
}
