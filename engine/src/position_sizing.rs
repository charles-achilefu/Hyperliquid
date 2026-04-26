//! Position Sizing: Kelly-ATR-Liquidity Adaptive Model
//! Uses Nautilus instrument precision and account state

use nautilus_models::{
    instrument::Instrument,
    price::Price,
    quantity::Quantity,
};
use pyo3::prelude::*;

#[pyclass]
pub struct PositionSizer {
    #[pyo3(get)]
    pub account_balance: f64,
    #[pyo3(get)]
    pub max_risk_per_trade: f64,
    #[pyo3(get)]
    pub kelly_fraction: f64,
}

#[pymethods]
impl PositionSizer {
    #[new]
    fn new(account_balance: f64) -> Self {
        Self {
            account_balance,
            max_risk_per_trade: 0.02, // 2% default
            kelly_fraction: 0.25,     // Quarter-Kelly default
        }
    }

    /// Calculate position size using Kelly-ATR-Liquidity model
    /// Returns quantity in base currency units
    fn calculate_size(
        &self,
        instrument: &Instrument,
        entry_price: f64,
        stop_loss: f64,
        atr: f64,
        win_rate: f64,
        avg_win_loss_ratio: f64,
        volume_24h: f64,
    ) -> PyResult<f64> {
        if entry_price <= 0.0 || stop_loss <= 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "Invalid price values"
            ));
        }

        let risk_amount = self.account_balance * self.max_risk_per_trade;
        let price_risk = (entry_price - stop_loss).abs();

        if price_risk == 0.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "Stop loss equals entry price"
            ));
        }

        // Base position size from risk amount
        let base_size = risk_amount / price_risk;

        // Kelly criterion adjustment
        let kelly = self.calculate_kelly(win_rate, avg_win_loss_ratio);
        let kelly_adjusted = base_size * kelly;

        // ATR volatility adjustment (reduce size in high volatility)
        let atr_ratio = atr / entry_price;
        let vol_adjustment = if atr_ratio > 0.05 {
            0.5 // High volatility: halve position
        } else if atr_ratio > 0.03 {
            0.75
        } else {
            1.0
        };

        // Liquidity adjustment (based on 24h volume)
        let liq_adjustment = if volume_24h < 1_000_000.0 {
            0.25 // Very low liquidity
        } else if volume_24h < 10_000_000.0 {
            0.5
        } else if volume_24h < 100_000_000.0 {
            0.75
        } else {
            1.0
        };

        let final_size = kelly_adjusted * vol_adjustment * liq_adjustment;

        // Round to instrument precision
        let lot_size = instrument.lot_size.as_f64();
        let rounded_size = (final_size / lot_size).floor() * lot_size;

        Ok(rounded_size.max(lot_size)) // Minimum 1 lot
    }

    /// Calculate Kelly fraction
    fn calculate_kelly(&self, win_rate: f64, win_loss_ratio: f64) -> f64 {
        if win_rate <= 0.0 || win_rate >= 1.0 || win_loss_ratio <= 0.0 {
            return self.kelly_fraction; // Fallback to default
        }

        // Kelly formula: W - (1-W)/R
        let raw_kelly = win_rate - (1.0 - win_rate) / win_loss_ratio;
        
        // Apply fractional Kelly (more conservative)
        (raw_kelly * self.kelly_fraction).clamp(0.05, 0.5)
    }

    /// Update account balance
    fn set_balance(&mut self, balance: f64) {
        self.account_balance = balance;
    }

    /// Set maximum risk per trade (0.0 to 1.0)
    fn set_max_risk(&mut self, risk: f64) -> PyResult<()> {
        if risk < 0.0 || risk > 0.1 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "Risk must be between 0.0 and 0.1 (10%)"
            ));
        }
        self.max_risk_per_trade = risk;
        Ok(())
    }

    /// Set Kelly fraction (0.0 to 1.0)
    fn set_kelly_fraction(&mut self, fraction: f64) -> PyResult<()> {
        if fraction < 0.0 || fraction > 1.0 {
            return Err(pyo3::exceptions::PyValueError::new_err(
                "Kelly fraction must be between 0.0 and 1.0"
            ));
        }
        self.kelly_fraction = fraction;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_kelly_calculation() {
        let sizer = PositionSizer::new(100_000.0);
        
        // 60% win rate, 2:1 reward:risk
        let kelly = sizer.calculate_kelly(0.6, 2.0);
        assert!(kelly > 0.0 && kelly < 0.5);
        
        // 40% win rate, 1:1 reward:risk (negative expectation)
        let kelly = sizer.calculate_kelly(0.4, 1.0);
        assert!(kelly < 0.2); // Should be very small
    }
}
