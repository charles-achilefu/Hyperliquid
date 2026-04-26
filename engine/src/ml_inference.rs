//! ML Inference Engine with ONNX Runtime
//! Real ONNX model loading and inference, not fake logistic functions

use pyo3::prelude::*;
use ndarray::{Array2, Axis};
use ort::{Session, Value};
use std::path::PathBuf;

#[pyclass]
pub struct MlInferenceEngine {
    session: Option<Session>,
    #[pyo3(get)]
    pub model_loaded: bool,
    #[pyo3(get)]
    pub confidence_shrinkage: f64,
}

#[pymethods]
impl MlInferenceEngine {
    #[new]
    fn new() -> Self {
        Self {
            session: None,
            model_loaded: false,
            confidence_shrinkage: 0.15, // Bayesian shrinkage factor
        }
    }

    /// Load ONNX model from file
    fn load_model(&mut self, model_path: &str) -> PyResult<()> {
        let path = PathBuf::from(model_path);
        
        if !path.exists() {
            return Err(pyo3::exceptions::PyFileNotFoundError::new_err(format!(
                "Model file not found: {}", model_path
            )));
        }

        self.session = Some(
            Session::builder()?
                .with_optimization_level(ort::GraphOptimizationLevel::Level3)?
                .commit_from_file(path)?
        );
        
        self.model_loaded = true;
        Ok(())
    }

    /// Run inference on feature vector
    /// Features: [bbw_zscore, adx, chop, corr, volume_ratio, momentum_5m, momentum_15m, ...]
    fn predict(&self, features: Vec<f64>) -> PyResult<(f64, f64)> {
        if !self.model_loaded {
            return Err(pyo3::exceptions::PyRuntimeError::new_err(
                "Model not loaded. Call load_model() first."
            ));
        }

        let session = self.session.as_ref().ok_or_else(|| {
            pyo3::exceptions::PyRuntimeError::new_err("Session not initialized")
        })?;

        // Create input tensor: shape [1, n_features]
        let n_features = features.len();
        let array = Array2::from_shape_vec((1, n_features), features)
            .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;

        // Convert to ONNX tensor
        let value = Value::from_array(array)?;

        // Run inference
        let outputs = session.run(vec![value])?;
        
        // Extract prediction (assuming single output: probability of positive return)
        let output_tensor = outputs.first()
            .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("No output from model"))?;
        
        let pred_array: ndarray::ArrayViewD::<f32> = output_tensor.try_extract()?;
        let pred_value = pred_array.iter().next()
            .ok_or_else(|| pyo3::exceptions::PyRuntimeError::new_err("Empty output"))?;

        let raw_probability = *pred_value as f64;
        
        // Apply Bayesian confidence shrinkage toward prior (0.5)
        // Correct formula: shrunk = prior * shrinkage + raw * (1 - shrinkage)
        let prior = 0.5;
        let s = self.confidence_shrinkage.clamp(0.0, 1.0);
        let shrunk_confidence = prior * s + raw_probability * (1.0 - s);
        let shrunk_confidence = shrunk_confidence.clamp(0.0, 1.0);

        Ok((raw_probability, shrunk_confidence))
    }

    /// Batch prediction for multiple samples
    fn predict_batch(&self, features_batch: Vec<Vec<f64>>) -> PyResult<Vec<(f64, f64)>> {
        if !self.model_loaded {
            return Err(pyo3::exceptions::PyRuntimeError::new_err(
                "Model not loaded. Call load_model() first."
            ));
        }

        let mut results = Vec::with_capacity(features_batch.len());
        
        for features in features_batch {
            results.push(self.predict(features)?);
        }

        Ok(results)
    }

    /// Get expected feature count (from model metadata)
    fn get_feature_count(&self) -> PyResult<usize> {
        if !self.model_loaded {
            return Err(pyo3::exceptions::PyRuntimeError::new_err(
                "Model not loaded"
            ));
        }

        let session = self.session.as_ref().unwrap();
        
        // Get input shape from model metadata
        let inputs = &session.inputs;
        if inputs.is_empty() {
            return Err(pyo3::exceptions::PyRuntimeError::new_err("No inputs defined"));
        }

        match &inputs[0].input_type {
            ort::InputType::TensorInfo(info) => {
                let dims = &info.dimensions;
                if dims.len() != 2 {
                    return Err(pyo3::exceptions::PyRuntimeError::new_err(
                        "Expected 2D input [batch, features]"
                    ));
                }
                // Second dimension is feature count
                Ok(dims[1] as usize)
            }
            _ => Err(pyo3::exceptions::PyTypeError::new_err(
                "Expected tensor input type"
            )),
        }
    }
}

/// Fallback predictor when model is not available (simple heuristic)
#[pyclass]
pub struct HeuristicPredictor {
    #[pyo3(get)]
    pub enabled: bool,
}

#[pymethods]
impl HeuristicPredictor {
    #[new]
    fn new() -> Self {
        Self { enabled: true }
    }

    fn predict(&self, bbw_zscore: f64, adx: f64, regime_score: f64) -> f64 {
        // Simple heuristic: weighted combination of signals
        let bbw_signal = bbw_zscore.clamp(-2.0, 2.0) / 2.0; // Normalize to [-1, 1]
        let trend_signal = if adx > 30.0 { 1.0 } else if adx > 20.0 { 0.5 } else { 0.0 };
        
        let raw_score = 0.4 * bbw_signal + 0.3 * trend_signal + 0.3 * regime_score;
        
        // Convert to probability using sigmoid
        1.0 / (1.0 + (-raw_score).exp())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_heuristic_predictor() {
        let predictor = HeuristicPredictor::new();
        
        // High BBW z-score + strong trend should give high probability
        let prob = predictor.predict(2.0, 35.0, 0.8);
        assert!(prob > 0.7);
        
        // Low BBW z-score + weak trend should give low probability
        let prob = predictor.predict(-2.0, 10.0, -0.5);
        assert!(prob < 0.3);
    }
}
