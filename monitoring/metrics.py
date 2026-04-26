"""
Monitoring Module for MFT Swing-Scalp System

Brier score calibration, KL divergence drift detection,
Prometheus metrics export, and Grafana dashboard setup.
"""

import os
import json
import time
import numpy as np
from typing import Dict, List, Optional
from datetime import datetime, timedelta
from collections import deque
from dataclasses import dataclass, asdict


@dataclass
class PredictionRecord:
    """Record of a single prediction for calibration tracking."""
    timestamp: int
    predicted_prob: float
    actual_outcome: int  # 0 or 1
    confidence: float


class BrierMonitor:
    """
    Monitor ML model calibration using Brier score.
    
    Brier score = mean((predicted - actual)^2)
    Lower is better (0 = perfect calibration)
    """
    
    def __init__(self, window_size: int = 100):
        self.window_size = window_size
        self.predictions: deque = deque(maxlen=window_size)
        
    def record_prediction(
        self,
        predicted_prob: float,
        actual_outcome: int,
        confidence: float = 1.0,
    ):
        """Record a prediction for later calibration calculation."""
        record = PredictionRecord(
            timestamp=int(time.time() * 1000),
            predicted_prob=predicted_prob,
            actual_outcome=actual_outcome,
            confidence=confidence,
        )
        self.predictions.append(record)
    
    def compute(self) -> Optional[float]:
        """Compute current Brier score."""
        if len(self.predictions) < 10:
            return None
        
        preds = list(self.predictions)
        brier_scores = [
            (p.predicted_prob - p.actual_outcome) ** 2
            for p in preds
        ]
        
        return np.mean(brier_scores)
    
    def compute_rolling(self, window: int = 20) -> List[float]:
        """Compute rolling Brier scores."""
        if len(self.predictions) < window:
            return []
        
        preds = list(self.predictions)
        rolling_scores = []
        
        for i in range(len(preds) - window + 1):
            window_preds = preds[i:i + window]
            score = np.mean([
                (p.predicted_prob - p.actual_outcome) ** 2
                for p in window_preds
            ])
            rolling_scores.append(score)
        
        return rolling_scores
    
    def is_calibrated(self, threshold: float = 0.22) -> bool:
        """Check if model is well-calibrated."""
        score = self.compute()
        if score is None:
            return True  # Not enough data yet
        return score <= threshold
    
    def get_stats(self) -> Dict:
        """Get calibration statistics."""
        score = self.compute()
        
        if score is None:
            return {"status": "insufficient_data", "count": len(self.predictions)}
        
        return {
            "brier_score": score,
            "calibrated": score <= 0.22,
            "count": len(self.predictions),
            "mean_predicted": np.mean([p.predicted_prob for p in self.predictions]),
            "mean_actual": np.mean([p.actual_outcome for p in self.predictions]),
        }


class KLMonitor:
    """
    Monitor feature distribution drift using KL divergence.
    
    Compares recent feature distribution to reference (training) distribution.
    High KL divergence indicates distribution shift.
    """
    
    def __init__(self, n_bins: int = 20, window_size: int = 100):
        self.n_bins = n_bins
        self.window_size = window_size
        self.reference_distributions: Dict[str, np.ndarray] = {}
        self.recent_values: Dict[str, deque] = {}
        
    def set_reference(
        self,
        feature_name: str,
        reference_data: np.ndarray,
    ):
        """Set reference distribution for a feature."""
        # Compute histogram
        hist, bin_edges = np.histogram(
            reference_data,
            bins=self.n_bins,
            density=True,
        )
        
        # Normalize to probability distribution
        hist = hist / hist.sum()
        hist = hist + 1e-10  # Avoid zero probabilities
        
        self.reference_distributions[feature_name] = hist
        self.recent_values[feature_name] = deque(maxlen=self.window_size)
    
    def update(self, feature_name: str, value: float):
        """Update recent values for a feature."""
        if feature_name not in self.recent_values:
            self.recent_values[feature_name] = deque(maxlen=self.window_size)
        
        self.recent_values[feature_name].append(value)
    
    def compute_kl_divergence(self, feature_name: str) -> Optional[float]:
        """Compute KL divergence for a feature."""
        if feature_name not in self.reference_distributions:
            return None
        
        if len(self.recent_values[feature_name]) < 20:
            return None
        
        # Get reference distribution
        ref_dist = self.reference_distributions[feature_name]
        
        # Compute current distribution
        current_values = list(self.recent_values[feature_name])
        hist, _ = np.histogram(
            current_values,
            bins=self.n_bins,
            range=(np.min(current_values), np.max(current_values)),
            density=True,
        )
        
        curr_dist = hist / hist.sum()
        curr_dist = curr_dist + 1e-10
        
        # KL divergence: D_KL(P || Q) = sum(P * log(P/Q))
        kl_div = np.sum(ref_dist * np.log(ref_dist / curr_dist))
        
        return kl_div
    
    def check_drift(self, threshold: float = 0.15) -> Dict[str, bool]:
        """Check all features for drift."""
        drift_status = {}
        
        for feature in self.reference_distributions:
            kl = self.compute_kl_divergence(feature)
            if kl is not None:
                drift_status[feature] = kl > threshold
        
        return drift_status
    
    def get_max_drift(self) -> Optional[float]:
        """Get maximum KL divergence across all features."""
        max_kl = None
        
        for feature in self.reference_distributions:
            kl = self.compute_kl_divergence(feature)
            if kl is not None:
                if max_kl is None or kl > max_kl:
                    max_kl = kl
        
        return max_kl


class MetricsExporter:
    """Export metrics to Prometheus format."""
    
    def __init__(self, port: int = 9090):
        self.port = port
        self.metrics: Dict[str, float] = {}
        self.histograms: Dict[str, List[float]] = {}
        
    def set_gauge(self, name: str, value: float, labels: Optional[Dict] = None):
        """Set a gauge metric."""
        key = self._make_key(name, labels)
        self.metrics[key] = value
    
    def observe_histogram(self, name: str, value: float, labels: Optional[Dict] = None):
        """Observe a histogram value."""
        key = self._make_key(name, labels)
        if key not in self.histograms:
            self.histograms[key] = []
        self.histograms[key].append(value)
    
    def _make_key(self, name: str, labels: Optional[Dict] = None) -> str:
        """Create metric key with optional labels."""
        if labels:
            label_str = ",".join(f'{k}="{v}"' for k, v in sorted(labels.items()))
            return f"{name}{{{label_str}}}"
        return name
    
    def generate_prometheus_output(self) -> str:
        """Generate Prometheus text format output."""
        lines = []
        
        # Gauges
        for key, value in self.metrics.items():
            lines.append(f"# TYPE mft_{key.split('{')[0]} gauge")
            lines.append(f"mft_{key} {value}")
        
        # Histograms
        for key, values in self.histograms.items():
            if not values:
                continue
            
            name = key.split("{")[0]
            lines.append(f"# TYPE mft_{name} histogram")
            
            # Simple histogram buckets
            buckets = [0.1, 0.3, 0.5, 0.7, 0.9, 1.0]
            cumulative = 0
            
            for bucket in buckets:
                count = sum(1 for v in values if v <= bucket)
                cumulative += count
                lines.append(f'mft_{name}_bucket{{le="{bucket}"}} {cumulative}')
            
            lines.append(f'mft_{name}_bucket{{le="+Inf"}} {len(values)}')
            lines.append(f'mft_{name}_sum {sum(values)}')
            lines.append(f'mft_{name}_count {len(values)}')
        
        return "\n".join(lines)
    
    def start_server(self):
        """Start Prometheus metrics HTTP server."""
        from http.server import HTTPServer, BaseHTTPRequestHandler
        
        class MetricsHandler(BaseHTTPRequestHandler):
            def do_GET(self):
                if self.path == "/metrics":
                    self.send_response(200)
                    self.send_header("Content-type", "text/plain")
                    self.end_headers()
                    self.wfile.write(self.generate_prometheus_output().encode())
                else:
                    self.send_response(404)
                    self.end_headers()
            
            def log_message(self, format, *args):
                pass  # Suppress logging
        
        server = HTTPServer(("0.0.0.0", self.port), MetricsHandler)
        print(f"Metrics server running on port {self.port}")
        server.serve_forever()


class RetrainScheduler:
    """Schedule and trigger model retraining."""
    
    def __init__(
        self,
        retrain_interval_days: int = 7,
        brier_threshold: float = 0.22,
        kl_threshold: float = 0.15,
    ):
        self.retrain_interval = timedelta(days=retrain_interval_days)
        self.brier_threshold = brier_threshold
        self.kl_threshold = kl_threshold
        self.last_retrain = datetime.now() - self.retrain_interval  # Allow immediate check
        
    def check_retrain_due(
        self,
        brier_score: Optional[float],
        max_kl_divergence: Optional[float],
    ) -> tuple:
        """
        Check if retraining is due.
        
        Returns: (should_retrain: bool, reason: str)
        """
        reasons = []
        
        # Check time-based schedule
        time_since_retrain = datetime.now() - self.last_retrain
        if time_since_retrain >= self.retrain_interval:
            reasons.append(f"Scheduled ({time_since_retrain.days} days)")
        
        # Check Brier score
        if brier_score is not None and brier_score > self.brier_threshold:
            reasons.append(f"Brier score high ({brier_score:.3f})")
        
        # Check KL divergence
        if max_kl_divergence is not None and max_kl_divergence > self.kl_threshold:
            reasons.append(f"Drift detected (KL={max_kl_divergence:.3f})")
        
        should_retrain = len(reasons) > 0
        reason = "; ".join(reasons) if reasons else "No retrain needed"
        
        return should_retrain, reason
    
    def trigger_retrain(self):
        """Mark retraining as triggered."""
        self.last_retrain = datetime.now()
    
    def get_next_scheduled(self) -> datetime:
        """Get next scheduled retrain time."""
        return self.last_retrain + self.retrain_interval


def create_grafana_dashboard_config() -> Dict:
    """Generate Grafana dashboard configuration."""
    dashboard = {
        "dashboard": {
            "title": "MFT Swing-Scalp Monitoring",
            "panels": [
                {
                    "id": 1,
                    "title": "Equity Curve",
                    "type": "graph",
                    "targets": [{"expr": "mft_equity"}],
                    "gridPos": {"h": 8, "w": 12, "x": 0, "y": 0},
                },
                {
                    "id": 2,
                    "title": "Brier Score",
                    "type": "graph",
                    "targets": [{"expr": "mft_brier_score"}],
                    "gridPos": {"h": 8, "w": 12, "x": 12, "y": 0},
                },
                {
                    "id": 3,
                    "title": "KL Drift",
                    "type": "graph",
                    "targets": [{"expr": "mft_kl_drift_max"}],
                    "gridPos": {"h": 8, "w": 12, "x": 0, "y": 8},
                },
                {
                    "id": 4,
                    "title": "Signal Win Rate",
                    "type": "stat",
                    "targets": [{"expr": "mft_win_rate"}],
                    "gridPos": {"h": 4, "w": 6, "x": 12, "y": 8},
                },
                {
                    "id": 5,
                    "title": "Circuit Breaker Status",
                    "type": "stat",
                    "targets": [{"expr": "mft_circuit_breaker_active"}],
                    "gridPos": {"h": 4, "w": 6, "x": 18, "y": 8},
                },
            ],
        }
    }
    
    return dashboard


if __name__ == "__main__":
    # Demo usage
    brier = BrierMonitor()
    kl = KLMonitor()
    
    # Simulate predictions
    for i in range(100):
        pred = np.random.uniform(0.3, 0.7)
        actual = 1 if np.random.random() < pred else 0
        brier.record_prediction(pred, actual)
    
    print("Brier Monitor Stats:", brier.get_stats())
    print("Is calibrated:", brier.is_calibrated())
    
    # Demo scheduler
    scheduler = RetrainScheduler()
    should_retrain, reason = scheduler.check_retrain_due(0.25, 0.20)
    print(f"Retrain check: {should_retrain}, {reason}")
