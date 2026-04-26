"""
NautilusTrader Integration for MFT Swing-Scalp System

Strategy hook that connects Rust signal engine to NautilusTrader execution.
"""

import os
import json
from typing import Optional, Dict
from decimal import Decimal

from nautilus_trader.core.datetime import dt_to_unix_nanos
from nautilus_trader.model.data import Bar, BarType
from nautilus_trader.model.enums import OrderSide, TimeInForce
from nautilus_trader.model.identifiers import InstrumentId, Symbol, Venue
from nautilus_trader.model.objects import Price, Quantity
from nautilus_trader.live.config import LiveConfig
from nautilus_trader.strategy.strategy import Strategy


class MftSwingScalpStrategy(Strategy):
    """
    MFT Swing-Scalp strategy integrated with NautilusTrader.
    
    Connects to Rust signal engine via shared state or IPC.
    Implements multi-stage exits and circuit breakers.
    """

    def __init__(self, config: LiveConfig):
        super().__init__(config)
        
        # Configuration
        self.symbol = config.instrument_id.symbol.value
        self.rust_engine_path = getattr(config, "rust_engine_path", None)
        self.max_position_pct = getattr(config, "max_position_pct", 0.02)
        self.initial_equity = getattr(config, "initial_equity", 10000.0)
        
        # State
        self.current_equity = self.initial_equity
        self.position_open = False
        self.entry_price = 0.0
        self.tp1_hit = False
        self.tp2_hit = False
        
        # Circuit breaker state
        self.consecutive_losses = 0
        self.daily_pnl = 0.0
        
        # Feature cache for Rust engine
        self.feature_cache = {}
        
        # Correlation detector (Python fallback)
        self.corr_detector = None
        
    def on_start(self):
        """Called when strategy starts."""
        self.log.info(f"Starting MFT Swing-Scalp for {self.symbol}")
        
        # Request historical data for warm-up
        self.request_bars(
            bar_type=self.bar_type,
            start=self.config.start_time,
            end=self.config.end_time,
        )
        
        # Initialize correlation detector if BTC is available
        btc_id = InstrumentId(Symbol("BTC"), Venue("BINANCE"))
        if btc_id != self.config.instrument_id:
            self.subscribe_bars(BarType.from_str(f"{btc_id}-5M-LAST-EXTERNAL"))
    
    def on_bar(self, bar: Bar):
        """Called on each new bar."""
        # Convert Nautilus Bar → Rust SignalInput
        rust_input = self._map_bar_to_rust(bar)
        
        if rust_input is None:
            return
        
        # Process through signal logic (would call Rust in production)
        signal = self._process_signal(rust_input, bar)
        
        # Execute if signal != Flat
        if signal["signal"] != "Flat":
            self._execute_signal(bar.instrument_id, signal)
    
    def _map_bar_to_rust(self, bar: Bar) -> Optional[Dict]:
        """Convert Nautilus Bar to Rust SignalInput format."""
        try:
            # Extract OHLCV
            ohlcv = {
                "open": float(bar.open),
                "high": float(bar.high),
                "low": float(bar.low),
                "close": float(bar.close),
                "volume": float(bar.volume),
            }
            
            # Get cached features or compute defaults
            cvd = self.feature_cache.get("cvd", 0.0)
            cvd_delta = self.feature_cache.get("cvd_delta", 0.0)
            funding_rate = self.feature_cache.get("funding_rate", 0.0)
            
            # BBW Z-Score would be computed by Rust engine
            bbw_z_5m = self.feature_cache.get("bbw_z_5m", 0.0)
            bbw_z_15m = self.feature_cache.get("bbw_z_15m", 0.0)
            
            # ADX/Choppiness
            adx_14 = self.feature_cache.get("adx_14", 0.0)
            choppiness_14 = self.feature_cache.get("choppiness_14", 50.0)
            
            # Correlation
            btc_corr = self.feature_cache.get("btc_correlation", 1.0)
            
            return {
                "timestamp": bar.ts_event // 1_000_000,  # Convert to ms
                "ohlcv": ohlcv,
                "cvd": cvd,
                "cvd_delta": cvd_delta,
                "funding_rate": funding_rate,
                "bbw_z_5m": bbw_z_5m,
                "bbw_z_15m": bbw_z_15m,
                "adx_14": adx_14,
                "choppiness_14": choppiness_14,
                "btc_correlation": btc_corr,
            }
            
        except Exception as e:
            self.log.error(f"Error mapping bar to Rust input: {e}")
            return None
    
    def _process_signal(self, rust_input: Dict, bar: Bar) -> Dict:
        """
        Process signal through Rust engine or Python fallback.
        
        In production, this would:
        1. Serialize rust_input to JSON/binary
        2. Call Rust engine via FFI or IPC
        3. Deserialize SignalOutput
        """
        # Python fallback implementation
        bbw_z = rust_input.get("bbw_z_5m", 0.0)
        adx = rust_input.get("adx_14", 0.0)
        
        # Simple rule-based signal
        signal = "Flat"
        confidence = 0.5
        reason = []
        
        # BBW expansion signal
        if bbw_z > 1.5:
            signal = "Long"
            confidence = min(0.8, 0.5 + bbw_z * 0.1)
            reason.append("BBW expansion")
        elif bbw_z < -1.5:
            signal = "Short"
            confidence = min(0.8, 0.5 + abs(bbw_z) * 0.1)
            reason.append("BBW contraction")
        
        # ADX confirmation
        if adx > 25.0:
            confidence *= 1.1
            reason.append(f"ADX trend ({adx:.0f})")
        
        # Check circuit breakers
        if not self._allow_trade():
            signal = "Flat"
            reason.append("Circuit breaker active")
        
        # Calculate position size
        atr = (rust_input["ohlcv"]["high"] - rust_input["ohlcv"]["low"])
        size_pct = self._calculate_position_size(confidence, atr / rust_input["ohlcv"]["close"])
        
        # Calculate stops and targets
        close = rust_input["ohlcv"]["close"]
        sl_distance = atr * 1.5
        tp1_distance = max(close * 0.015, atr)
        tp2_distance = max(close * 0.03, atr * 2)
        
        if signal == "Long":
            stop_loss = close - sl_distance
            tp1 = close + tp1_distance
            tp2 = close + tp2_distance
        elif signal == "Short":
            stop_loss = close + sl_distance
            tp1 = close - tp1_distance
            tp2 = close - tp2_distance
        else:
            stop_loss = tp1 = tp2 = close
        
        return {
            "signal": signal,
            "confidence": confidence,
            "position_size_pct": size_pct,
            "stop_loss": stop_loss,
            "take_profit_1": tp1,
            "take_profit_2": tp2,
            "reason": ", ".join(reason) if reason else "No confluence",
        }
    
    def _execute_signal(self, instrument_id: InstrumentId, signal: Dict):
        """Execute signal via NautilusTrader."""
        if signal["signal"] == "Flat":
            return
        
        # Check if we already have a position
        if self.position_open:
            self.log.info("Position already open, skipping signal")
            return
        
        # Get current price
        current_price = self.cache.quote_tick(instrument_id).mid
        
        # Calculate quantity
        notional = self.current_equity * signal["position_size_pct"]
        quantity = notional / current_price
        
        # Round to instrument precision
        instrument = self.cache.instrument(instrument_id)
        quantity = Quantity.from_str(f"{quantity:.{instrument.size_precision}f}")
        
        # Create order
        side = OrderSide.BUY if signal["signal"] == "Long" else OrderSide.SELL
        
        order = self.order_factory.market(
            instrument_id=instrument_id,
            order_side=side,
            quantity=quantity,
            time_in_force=TimeInForce.IOC,
        )
        
        # Submit order
        self.submit_order(order)
        
        # Store trade info
        self.position_open = True
        self.entry_price = float(current_price)
        self.current_tp1 = signal["take_profit_1"]
        self.current_tp2 = signal["take_profit_2"]
        self.current_sl = signal["stop_loss"]
        self.trade_signal = signal
        
        self.log.info(
            f"Opened {signal['signal']} position: "
            f"entry={self.entry_price}, SL={self.current_sl}, "
            f"TP1={self.current_tp1}, TP2={self.current_tp2}, "
            f"reason={signal['reason']}"
        )
    
    def on_bar_update(self, bar: Bar):
        """Check for exit conditions on each bar."""
        if not self.position_open:
            return
        
        current_price = float(bar.close)
        
        # Check TP1
        if not self.tp1_hit:
            if self.trade_signal["signal"] == "Long" and current_price >= self.current_tp1:
                self._close_partial(0.3, "TP1 hit")
                self.tp1_hit = True
            elif self.trade_signal["signal"] == "Short" and current_price <= self.current_tp1:
                self._close_partial(0.3, "TP1 hit")
                self.tp1_hit = True
        
        # Check TP2 (momentum decay - simplified)
        if not self.tp2_hit and self.tp1_hit:
            # Would check BBW Z-Score here
            self._close_partial(0.4, "TP2")
            self.tp2_hit = True
        
        # Check stop loss
        if self.trade_signal["signal"] == "Long" and current_price <= self.current_sl:
            self._close_full("Stop loss")
        elif self.trade_signal["signal"] == "Short" and current_price >= self.current_sl:
            self._close_full("Stop loss")
    
    def _close_partial(self, pct: float, reason: str):
        """Close partial position."""
        if not self.position_open:
            return
        
        instrument_id = self.config.instrument_id
        instrument = self.cache.instrument(instrument_id)
        
        # Get current position
        position = self.cache.position(instrument_id)
        if position is None or position.is_closed:
            return
        
        # Calculate quantity to close
        close_qty = position.quantity * Decimal(str(pct))
        close_qty = Quantity.from_str(f"{close_qty:.{instrument.size_precision}f}")
        
        # Create close order
        side = OrderSide.SELL if position.side == OrderSide.BUY else OrderSide.BUY
        
        order = self.order_factory.market(
            instrument_id=instrument_id,
            order_side=side,
            quantity=close_qty,
            time_in_force=TimeInForce.IOC,
        )
        
        self.submit_order(order)
        self.log.info(f"Closed {pct*100:.0f}% position: {reason}")
    
    def _close_full(self, reason: str):
        """Close full position."""
        if not self.position_open:
            return
        
        instrument_id = self.config.instrument_id
        position = self.cache.position(instrument_id)
        
        if position is None or position.is_closed:
            return
        
        # Close entire position
        side = OrderSide.SELL if position.side == OrderSide.BUY else OrderSide.BUY
        
        order = self.order_factory.market(
            instrument_id=instrument_id,
            order_side=side,
            quantity=position.quantity,
            time_in_force=TimeInForce.IOC,
        )
        
        self.submit_order(order)
        
        self.position_open = False
        self.tp1_hit = False
        self.tp2_hit = False
        
        self.log.info(f"Closed position: {reason}")
    
    def _allow_trade(self) -> bool:
        """Check circuit breakers."""
        # Consecutive losses
        if self.consecutive_losses >= 4:
            self.log.warning("Circuit breaker: Loss streak")
            return False
        
        # Daily drawdown
        if self.daily_pnl < -self.initial_equity * 0.06:
            self.log.warning("Circuit breaker: Max drawdown")
            return False
        
        return True
    
    def _calculate_position_size(self, confidence: float, atr_pct: float) -> float:
        """Calculate position size based on Kelly-ATR-Liquidity model."""
        # Base Kelly (simplified)
        base_size = 0.01  # 1% base risk
        
        # Confidence adjustment
        conf_factor = min(1.0, confidence)
        
        # ATR adjustment (reduce size for high volatility)
        avg_atr = 0.02  # 2% average ATR
        atr_factor = 1.0 / (1.0 + max(0, (atr_pct - avg_atr) * 50))
        
        # Final size
        size = base_size * conf_factor * atr_factor
        
        # Clamp
        return max(0.001, min(0.02, size))


# Example configuration
def create_live_config(
    symbol: str = "SOL",
    venue: str = "HYPERLIQUID",
    testnet: bool = True,
) -> LiveConfig:
    """Create NautilusTrader live config for MFT strategy."""
    
    config = LiveConfig(
        trader_id="MFT_HL_01",
        log_level="INFO",
        strategy_id="MFT_SWING_SCALP",
        instrument_id=InstrumentId(Symbol(symbol), Venue(venue)),
        bar_type=BarType.from_str(f"{symbol}-{venue}-5M-BID-INTERNAL"),
        initial_equity=10000.0,
    )
    
    # Add Hyperliquid-specific config
    if testnet:
        config.gateway_url = "https://testnet.hyperliquid.xyz"
    else:
        config.gateway_url = "https://api.hyperliquid.xyz"
    
    return config
