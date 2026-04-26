"""
NautilusTrader Strategy - MFT Swing-Scalp System

This strategy integrates the Rust signal engine via PyO3 bindings,
providing zero-copy data passing between Nautilus Trader's Python runtime
and the high-performance Rust signal generation engine.
"""

from __future__ import annotations

from typing import Optional
from decimal import Decimal

from nautilus_trader.core.datetime import millis_to_nanos
from nautilus_trader.model.data import BarType, Bar
from nautilus_trader.model.enums import OrderSide, OrderType, TimeInForce
from nautilus_trader.model.identifiers import InstrumentId, StrategyId, TradeId
from nautilus_trader.model.objects import Price, Quantity
from nautilus_trader.live.strategy import Strategy

# Import Rust engine via PyO3
try:
    from mft_engine import (
        SignalRouter,
        CircuitBreakerManager,
        SignalType as RustSignalType,
        ConfluenceScore,
    )
    RUST_ENGINE_AVAILABLE = True
except ImportError:
    RUST_ENGINE_AVAILABLE = False
    print("WARNING: Rust engine not available. Using fallback mode.")


class MftSwingScalpStrategy(Strategy):
    """
    Multi-timeframe swing-scalp strategy using Rust signal engine.
    
    Features:
    - BBW Z-Score multi-timeframe volatility analysis
    - ADX/Choppiness regime filtering
    - BTC/ETH correlation-based baseline routing
    - ML inference with Bayesian confidence shrinkage
    - Kelly-ATR-Liquidity adaptive position sizing
    - Circuit breakers for risk management
    """

    def __init__(
        self,
        instrument_ids: list[InstrumentId],
        btc_bar_type: BarType,
        eth_bar_type: BarType,
        bar_types_5m: list[BarType],
        bar_types_15m: list[BarType],
        bar_types_1h: list[BarType],
        account_balance: float = 100_000.0,
        ml_model_path: Optional[str] = None,
        min_confluence: float = 0.65,
        max_daily_drawdown: float = 0.05,
    ) -> None:
        super().__init__()

        self.instrument_ids = instrument_ids
        self.btc_bar_type = btc_bar_type
        self.eth_bar_type = eth_bar_type
        self.bar_types_5m = bar_types_5m
        self.bar_types_15m = bar_types_15m
        self.bar_types_1h = bar_types_1h
        
        self.account_balance = account_balance
        self.ml_model_path = ml_model_path
        self.min_confluence = min_confluence
        self.max_daily_drawdown = max_daily_drawdown

        # Initialize Rust engine if available
        if RUST_ENGINE_AVAILABLE:
            self.router = SignalRouter()
            self.router.min_confluence = min_confluence
            self.router.set_account_balance(account_balance)
            
            self.circuit_breaker = CircuitBreakerManager()
            self.circuit_breaker.max_daily_drawdown = max_daily_drawdown
            
            if ml_model_path:
                try:
                    self.router.load_ml_model(ml_model_path)
                    self.log.info(f"Loaded ML model from {ml_model_path}")
                except Exception as e:
                    self.log.warning(f"Failed to load ML model: {e}")
        else:
            self.router = None
            self.circuit_breaker = None

        # State tracking
        from collections import deque
        self._bars_5m: dict[BarType, deque[Bar]] = {bt: deque(maxlen=200) for bt in bar_types_5m}
        self._bars_15m: dict[BarType, deque[Bar]] = {bt: deque(maxlen=200) for bt in bar_types_15m}
        self._bars_1h: dict[BarType, deque[Bar]] = {bt: deque(maxlen=200) for bt in bar_types_1h}
        # Replace Python list with deque for O(1) pops (GAP-PY1)
        self._btc_bars: deque[Bar] = deque(maxlen=100)
        self._eth_bars: deque[Bar] = deque(maxlen=100)
        
        self._last_signal_time: dict[InstrumentId, int] = {}
        self._active_positions: dict[InstrumentId, bool] = {}
        
        # Position management for bracket orders and time expiry
        self._position_info: dict[InstrumentId, dict] = {}  # Stores entry_price, stop_loss, take_profit, entry_time_ns, signal_type

    def on_start(self) -> None:
        """Initialize subscriptions when strategy starts."""
        self.log.info(f"Starting MFT Swing-Scalp Strategy")
        self.log.info(f"Rust Engine Available: {RUST_ENGINE_AVAILABLE}")
        
        if RUST_ENGINE_AVAILABLE:
            self.log.info(f"Status: {self.router.get_status()}")
            # Set starting balance for circuit breaker drawdown calculations
            self.circuit_breaker.set_starting_balance(self.account_balance)

        # Subscribe to all required bar types
        for bar_type in self.bar_types_5m + self.bar_types_15m + self.bar_types_1h:
            self.subscribe_bars(bar_type)
        
        self.subscribe_bars(self.btc_bar_type)
        self.subscribe_bars(self.eth_bar_type)

    def on_stop(self) -> None:
        """Cleanup when strategy stops."""
        self.log.info("Stopping MFT Swing-Scalp Strategy")

    def on_bar(self, bar: Bar) -> None:
        """
        Called when a new bar is received.
        Updates Rust engine and generates signals.
        Also checks for time-based expiry of open positions.
        """
        # Check time-based expiry for all active positions
        self._check_time_expiry(bar.ts_event)
        
        # Store bar in appropriate timeframe bucket
        bar_type = bar.bar_type
        
        if bar_type in self._bars_5m:
            self._update_and_store(bar, self._bars_5m[bar_type], "5m")
        elif bar_type in self._bars_15m:
            self._update_and_store(bar, self._bars_15m[bar_type], "15m")
        elif bar_type in self._bars_1h:
            self._update_and_store(bar, self._bars_1h[bar_type], "1h")
        elif bar_type == self.btc_bar_type:
            self._btc_bars.append(bar)
            # No need to pop - deque with maxlen handles this automatically
        elif bar_type == self.eth_bar_type:
            self._eth_bars.append(bar)
            # No need to pop - deque with maxlen handles this automatically

        # Update correlation detector when both BTC and ETH bars arrive
        if self.router and len(self._btc_bars) > 24 and len(self._eth_bars) > 24:
            try:
                self.router.update_correlation(self._btc_bars[-1], self._eth_bars[-1])
            except Exception as e:
                self.log.error(f"Correlation update failed: {e}")

        # Generate signals on 5m bars
        if bar_type in self._bars_5m and self.router:
            self._check_signals(bar)

    def _check_signals(self, trigger_bar: Bar) -> None:
        """Check for trading signals and execute orders."""
        if not self.router:
            return

        # Check circuit breakers
        if self.circuit_breaker and self.circuit_breaker.is_active():
            status = self.circuit_breaker.get_status()[0]
            self.log.warning(f"Circuit breaker active: {status.reason}")
            return

        # Get current instrument from bar
        instrument_id = trigger_bar.bar_type.instrument_id
        
        # Skip if we already have an active position
        if self._active_positions.get(instrument_id, False):
            return

        # Check cooldown (max 1 signal per minute per instrument)
        current_time_ns = trigger_bar.ts_event
        last_signal = self._last_signal_time.get(instrument_id, 0)
        if current_time_ns - last_signal < 60_000_000_000:  # 1 minute in nanos
            return

        # Get instrument for precision calculations
        instrument = self.cache.instrument(instrument_id)
        if not instrument:
            return

        # Calculate ATR (simplified - would use real ATR in production)
        atr = self._calculate_atr(instrument_id)
        if atr <= 0:
            return

        # Get 24h volume (from cache or external source)
        volume_24h = self._get_volume_24h(instrument_id)

        # Generate signal
        try:
            current_price = float(trigger_bar.close)
            signal = self.router.generate_signal(
                str(instrument_id),
                current_price,
                atr,
                volume_24h,
            )

            if signal:
                self._execute_signal(signal, instrument)
                self._last_signal_time[instrument_id] = current_time_ns
                
        except Exception as e:
            self.log.error(f"Signal generation failed: {e}")

    def _calculate_atr(self, instrument_id: InstrumentId) -> float:
        """Calculate ATR from stored bars for the specific instrument."""
        # Get bars for the specific instrument by iterating dict and matching instrument_id
        bars_1h = None
        for bt, bar_deque in self._bars_1h.items():
            if bt.instrument_id == instrument_id:
                bars_1h = bar_deque
                break
        
        if bars_1h is None or len(bars_1h) < 15:
            return 0.0

        # Simple ATR approximation using True Range
        tr_sum = 0.0
        for i in range(1, min(15, len(bars_1h))):
            high = float(bars_1h[i].high)
            low = float(bars_1h[i].low)
            prev_close = float(bars_1h[i-1].close)
            tr = max(high - low, abs(high - prev_close), abs(low - prev_close))
            tr_sum += tr

        return tr_sum / 14.0

    def _get_volume_24h(self, instrument_id: InstrumentId) -> float:
        """Get 24h volume from bar data (rolling sum of recent bars)."""
        # Use 1H bars to approximate 24h volume (last 24 bars)
        bars_1h = None
        for bt, bar_deque in self._bars_1h.items():
            if bt.instrument_id == instrument_id:
                bars_1h = bar_deque
                break
        
        if bars_1h is None or len(bars_1h) < 24:
            # Not enough data, use default
            return 50_000_000.0
        
        # Sum volume from last 24 1H bars
        volume_sum = 0.0
        for bar in bars_1h[-24:]:
            # Nautilus Bar volume is in base currency, convert to quote currency approx
            volume_sum += float(bar.volume) * float(bar.close)
        
        return volume_sum if volume_sum > 0 else 50_000_000.0

    def _execute_signal(self, signal, instrument) -> None:
        """Execute order with bracket (TP/SL) and time expiry."""
        from nautilus_trader.model.enums import TimeInForce, OrderType
        
        # Determine order side
        side = OrderSide.BUY if "Long" in str(signal.signal_type) else OrderSide.SELL
        
        # Calculate quantity based on risk
        entry_price = Price.from_str(str(signal.entry_price))
        stop_loss_price = Price.from_str(str(signal.stop_loss))
        
        # Risk-based position sizing
        risk_amount = self.account_balance * signal.position_size_pct
        price_risk = abs(float(entry_price) - float(stop_loss_price))
        
        if price_risk <= 0:
            return
            
        quantity = risk_amount / price_risk
        quantity = Quantity.from_str(str(round(quantity, instrument.size_precision)))
        
        # Calculate take-profit levels (scale-out strategy)
        # TP1 at 1.5R, TP2 at 3.0R
        r_multiple_tp1 = 1.5
        r_multiple_tp2 = 3.0
        
        if side == OrderSide.BUY:
            tp1_price = float(entry_price) + (r_multiple_tp1 * price_risk)
            tp2_price = float(entry_price) + (r_multiple_tp2 * price_risk)
        else:
            tp1_price = float(entry_price) - (r_multiple_tp1 * price_risk)
            tp2_price = float(entry_price) - (r_multiple_tp2 * price_risk)
        
        tp1_price_obj = Price.from_str(str(round(tp1_price, instrument.price_precision)))
        tp2_price_obj = Price.from_str(str(round(tp2_price, instrument.price_precision)))
        
        # Split quantity: 50% at TP1, 50% at TP2
        half_quantity = Quantity.from_str(str(round(float(quantity) * 0.5, instrument.size_precision)))
        
        # Store position info for time expiry tracking
        signal_type_str = str(signal.signal_type)
        is_scalp = "Scalp" in signal_type_str
        expiry_ns = 4 * 60 * 60 * 1_000_000_000 if is_scalp else 24 * 60 * 60 * 1_000_000_000  # 4h or 24h
        
        self._position_info[instrument.id] = {
            "entry_price": float(entry_price),
            "stop_loss": float(stop_loss_price),
            "take_profit_1": tp1_price,
            "take_profit_2": tp2_price,
            "entry_time_ns": self.clock.utc_now().value,
            "expiry_ns": expiry_ns,
            "signal_type": signal_type_str,
            "side": side,
            "quantity": quantity,
            "half_quantity": half_quantity,
            "tp1_filled": False,
        }
        
        # Create bracket orders using OCO (One-Cancels-Other) logic
        # Entry order (market order for immediate execution)
        # Use IOC (Immediate Or Cancel) for market orders, not GTC
        entry_order = self.order_factory.market(
            instrument_id=instrument.id,
            order_side=side,
            quantity=quantity,
            time_in_force=TimeInForce.IOC,
        )
        
        # Stop-loss order (stop market)
        stop_loss_order = self.order_factory.stop_market(
            instrument_id=instrument.id,
            order_side=OrderSide.SELL if side == OrderSide.BUY else OrderSide.BUY,
            quantity=quantity,
            trigger_price=stop_loss_price,
            time_in_force=TimeInForce.GTC,
            reduce_only=True,
        )
        
        # Take-profit 1 order (limit order for 50% position)
        tp1_order = self.order_factory.limit(
            instrument_id=instrument.id,
            order_side=OrderSide.SELL if side == OrderSide.BUY else OrderSide.BUY,
            quantity=half_quantity,
            price=tp1_price_obj,
            time_in_force=TimeInForce.GTC,
            reduce_only=True,
        )
        
        # Take-profit 2 order (limit order for remaining 50%)
        tp2_order = self.order_factory.limit(
            instrument_id=instrument.id,
            order_side=OrderSide.SELL if side == OrderSide.BUY else OrderSide.BUY,
            quantity=half_quantity,
            price=tp2_price_obj,
            time_in_force=TimeInForce.GTC,
            reduce_only=True,
        )
        
        # Submit entry order first
        self.submit_order(entry_order)
        
        # Submit bracket orders (will be activated after entry fills)
        # Note: In production, use NautilusTrader's OCO order type for atomic submission
        self.submit_order(stop_loss_order)
        self.submit_order(tp1_order)
        self.submit_order(tp2_order)
        
        self._active_positions[instrument.id] = True
        
        self.log.info(
            f"Bracket order submitted: {signal.signal_type} | "
            f"Entry: {signal.entry_price} | "
            f"SL: {signal.stop_loss} | "
            f"TP1: {tp1_price:.4f} (50%) | "
            f"TP2: {tp2_price:.4f} (50%) | "
            f"Qty: {quantity} | "
            f"Expiry: {expiry_ns // 1_000_000_000}s"
        )

    def on_fill(self, fill) -> None:
        """Handle order fills - track partial fills and update position state."""
        instrument_id = fill.instrument_id
        
        # Get position info for this instrument
        pos_info = self._position_info.get(instrument_id)
        if not pos_info:
            return
        
        # Log fill details
        self.log.info(
            f"Fill received: {fill.order_side} | "
            f"Qty: {fill.last_qty} | "
            f"Price: {fill.last_px} | "
            f"OrderType: {fill.order_type}"
        )
        
        # Track TP1 fill for trailing stop logic
        if pos_info.get("side") == OrderSide.BUY:
            # Long position
            if fill.order_side == OrderSide.SELL and fill.order_type == OrderType.LIMIT:
                # This is a TP fill (selling to close long)
                tp_price = pos_info.get("take_profit_1", 0)
                if abs(float(fill.last_px) - tp_price) < 0.0001 * tp_price:  # Within 0.01%
                    pos_info["tp1_filled"] = True
                    self.log.info(f"TP1 filled for {instrument_id} - remaining position will run to TP2")
        else:
            # Short position
            if fill.order_side == OrderSide.BUY and fill.order_type == OrderType.LIMIT:
                # This is a TP fill (buying to close short)
                tp_price = pos_info.get("take_profit_1", 0)
                if abs(float(fill.last_px) - tp_price) < 0.0001 * tp_price:  # Within 0.01%
                    pos_info["tp1_filled"] = True
                    self.log.info(f"TP1 filled for {instrument_id} - remaining position will run to TP2")
        
        # Check if position is fully closed (all fills complete)
        # This is handled by on_position_closed callback

    def _check_time_expiry(self, current_time_ns: int) -> None:
        """Check and close positions that have exceeded their time expiry."""
        now = current_time_ns
        
        for instrument_id, pos_info in list(self._position_info.items()):
            if not self._active_positions.get(instrument_id, False):
                continue
            
            entry_time_ns = pos_info.get("entry_time_ns", 0)
            expiry_ns = pos_info.get("expiry_ns", 24 * 60 * 60 * 1_000_000_000)  # Default 24h
            
            elapsed_ns = now - entry_time_ns
            
            if elapsed_ns >= expiry_ns:
                # Position has expired - cancel all open orders first to prevent double-close
                self.cancel_all_orders(instrument_id)
                
                # Submit market close order
                signal_type = pos_info.get("signal_type", "Unknown")
                side = pos_info.get("side")
                quantity_str = str(pos_info.get("quantity", "0"))
                
                # Determine close side (opposite of entry)
                close_side = OrderSide.SELL if side == OrderSide.BUY else OrderSide.BUY
                
                try:
                    quantity = Quantity.from_str(quantity_str)
                    
                    # Use IOC for market close order
                    close_order = self.order_factory.market(
                        instrument_id=instrument_id,
                        order_side=close_side,
                        quantity=quantity,
                        time_in_force=TimeInForce.IOC,
                        reduce_only=True,
                    )
                    
                    self.submit_order(close_order)
                    
                    # Clean up position info to prevent stale data
                    del self._position_info[instrument_id]
                    
                    self.log.warning(
                        f"Time expiry triggered for {instrument_id}: "
                        f"{signal_type} held for {elapsed_ns // 1_000_000_000}s "
                        f"(max: {expiry_ns // 1_000_000_000}s) - closing position"
                    )
                except Exception as e:
                    self.log.error(f"Failed to submit time expiry close order: {e}")

    def _update_and_store(self, bar: Bar, storage: deque[Bar], timeframe: str) -> None:
        """Store bar and update Rust engine.
        
        Note: storage is now a deque with maxlen=200, so no manual pop needed.
        """
        storage.append(bar)
        # No need to pop - deque with maxlen handles this automatically
        
        if self.router:
            try:
                self.router.update(bar, timeframe)
            except Exception as e:
                self.log.error(f"Engine update failed for {timeframe}: {e}")

    def on_start(self) -> None:
        """Initialize subscriptions when strategy starts."""
        self.log.info(f"Starting MFT Swing-Scalp Strategy")
        self.log.info(f"Rust Engine Available: {RUST_ENGINE_AVAILABLE}")
        
        if RUST_ENGINE_AVAILABLE:
            self.log.info(f"Status: {self.router.get_status()}")
            # Set starting balance for circuit breaker drawdown calculations
            self.circuit_breaker.set_starting_balance(self.account_balance)

        # Subscribe to all required bar types
        for bar_type in self.bar_types_5m + self.bar_types_15m + self.bar_types_1h:
            self.subscribe_bars(bar_type)
        
        self.subscribe_bars(self.btc_bar_type)
        self.subscribe_bars(self.eth_bar_type)

    def on_position_closed(self, position) -> None:
        """Called when position is closed."""
        self.log.info(f"Position closed: {position}")
        
        # Record PnL for circuit breakers
        if self.circuit_breaker and position.realized_pnl:
            pnl = float(position.realized_pnl)
            if pnl < 0:
                self.circuit_breaker.record_loss(pnl)
            else:
                self.circuit_breaker.record_win(pnl)
        
        # Reset position flag
        self._active_positions[position.instrument_id] = False
        
        # Clean up position info
        if position.instrument_id in self._position_info:
            del self._position_info[position.instrument_id]

    def on_halted(self, instrument_id: InstrumentId) -> None:
        """Handle trading halt."""
        self.log.warning(f"Trading halted for {instrument_id}")
