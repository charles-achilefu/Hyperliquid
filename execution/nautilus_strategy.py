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
        self._bars_5m: dict[BarType, list[Bar]] = {bt: [] for bt in bar_types_5m}
        self._bars_15m: dict[BarType, list[Bar]] = {bt: [] for bt in bar_types_15m}
        self._bars_1h: dict[BarType, list[Bar]] = {bt: [] for bt in bar_types_1h}
        self._btc_bars: list[Bar] = []
        self._eth_bars: list[Bar] = []
        
        self._last_signal_time: dict[InstrumentId, int] = {}
        self._active_positions: dict[InstrumentId, bool] = {}

    def on_start(self) -> None:
        """Initialize subscriptions when strategy starts."""
        self.log.info(f"Starting MFT Swing-Scalp Strategy")
        self.log.info(f"Rust Engine Available: {RUST_ENGINE_AVAILABLE}")
        
        if RUST_ENGINE_AVAILABLE:
            self.log.info(f"Status: {self.router.get_status()}")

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
        """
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
            if len(self._btc_bars) > 100:
                self._btc_bars.pop(0)
        elif bar_type == self.eth_bar_type:
            self._eth_bars.append(bar)
            if len(self._eth_bars) > 100:
                self._eth_bars.pop(0)

        # Update correlation detector when both BTC and ETH bars arrive
        if self.router and len(self._btc_bars) > 24 and len(self._eth_bars) > 24:
            try:
                self.router.update_correlation(self._btc_bars[-1], self._eth_bars[-1])
            except Exception as e:
                self.log.error(f"Correlation update failed: {e}")

        # Generate signals on 5m bars
        if bar_type in self._bars_5m and self.router:
            self._check_signals(bar)

    def _update_and_store(self, bar: Bar, storage: list[Bar], timeframe: str) -> None:
        """Store bar and update Rust engine."""
        storage.append(bar)
        if len(storage) > 200:  # Keep last 200 bars
            storage.pop(0)
        
        if self.router:
            try:
                self.router.update(bar, timeframe)
            except Exception as e:
                self.log.error(f"Engine update failed for {timeframe}: {e}")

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
        # Get bars for the specific instrument
        bars_1h = self._bars_1h.get(instrument_id, [])
        if len(bars_1h) < 15:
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
        bars_1h = self._bars_1h.get(instrument_id, [])
        if len(bars_1h) < 24:
            # Not enough data, use default
            return 50_000_000.0
        
        # Sum volume from last 24 1H bars
        volume_sum = 0.0
        for bar in bars_1h[-24:]:
            # Nautilus Bar volume is in base currency, convert to quote currency approx
            volume_sum += float(bar.volume) * float(bar.close)
        
        return volume_sum if volume_sum > 0 else 50_000_000.0

    def _execute_signal(self, signal, instrument) -> None:
        """Execute order based on signal."""
        # Determine order side
        side = OrderSide.BUY if "Long" in str(signal.signal_type) else OrderSide.SELL

        # Calculate quantity
        entry_price = Price.from_str(str(signal.entry_price))
        stop_loss = Price.from_str(str(signal.stop_loss))
        
        # Risk-based position sizing
        risk_amount = self.account_balance * signal.position_size_pct
        price_risk = abs(float(entry_price) - float(stop_loss))
        
        if price_risk <= 0:
            return
            
        quantity = risk_amount / price_risk
        quantity = Quantity.from_str(str(round(quantity, instrument.size_precision)))

        # Submit market order
        order = self.order_factory.market(
            instrument_id=instrument.id,
            order_side=side,
            quantity=quantity,
            time_in_force=TimeInForce.GTC,
        )

        self.submit_order(order)
        self._active_positions[instrument.id] = True
        
        self.log.info(
            f"Signal executed: {signal.signal_type} | "
            f"Price: {signal.entry_price} | "
            f"Qty: {quantity} | "
            f"Confidence: {signal.confidence:.3f} | "
            f"Confluence: {signal.confluence_score:.3f}"
        )

    def on_fill(self, fill) -> None:
        """Handle order fills."""
        if fill.order_side == OrderSide.BUY:
            # Opening long or closing short
            pass
        else:
            # Opening short or closing long
            pass

    def on_position_opened(self, position) -> None:
        """Called when position is opened."""
        self.log.info(f"Position opened: {position}")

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

    def on_halted(self, instrument_id: InstrumentId) -> None:
        """Handle trading halt."""
        self.log.warning(f"Trading halted for {instrument_id}")
