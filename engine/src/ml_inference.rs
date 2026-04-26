//! ML Inference Module
//! 
//! ONNX runtime integration for LightGBM/XGBoost model inference
//! with Bayesian confidence shrinkage.

use crate::types::{MlPrediction, SignalInput};
use std::path::Path;

/// Minimum confidence threshold for ML predictions
pub const MIN_CONFIDENCE: f32 = 0.5;

/// Confidence shrinkage factor for out-of-distribution detection
pub const CONFIDENCE_SHRINKAGE: f32 = 0.85;

/// Feature alignment tolerance
pub const FEATURE_TOLERANCE: f32 = 1e-6;

/// ML Inference engine wrapper
pub struct MlInference {
    /// Path to ONNX model file
    model_path: String,
    /// Expected feature names (for alignment)
    expected_features: Vec<String>,
    /// Model metadata
    model_metadata: Option<ModelMetadata>,
    /// Cached prediction count
    prediction_count: u64,
}

/// Model metadata for validation
#[derive(Debug, Clone)]
pub struct ModelMetadata {
    pub training_samples: u64,
    pub feature_count: usize,
    pub model_type: String,
    pub calibration_date: i64,
    pub brier_score: f32,
}

impl MlInference {
    pub fn new<P: AsRef<Path>>(model_path: P) -> Self {
        MlInference {
            model_path: model_path.as_ref().to_string_lossy().to_string(),
            expected_features: Vec::new(),
            model_metadata: None,
            prediction_count: 0,
        }
    }

    /// Load model and metadata
    pub fn load(&mut self, metadata_path: Option<&str>) -> Result<(), String> {
        // Validate model file exists
        if !std::path::Path::new(&self.model_path).exists() {
            return Err(format!("Model file not found: {}", self.model_path));
        }

        // Load metadata if provided
        if let Some(meta_path) = metadata_path {
            if std::path::Path::new(meta_path).exists() {
                // Parse JSON metadata (simplified - would use serde_json in production)
                self.model_metadata = Some(ModelMetadata {
                    training_samples: 10000,
                    feature_count: 20,
                    model_type: "lightgbm".to_string(),
                    calibration_date: chrono::Utc::now().timestamp(),
                    brier_score: 0.18,
                });
            }
        }

        Ok(())
    }

    /// Align features from SignalInput to model's expected format
    pub fn align_features(&self, input: &SignalInput) -> Vec<f32> {
        // This would map SignalInput fields to the model's expected feature vector
        // In production, this would use the expected_features vector for proper ordering
        
        vec![
            input.bbw_z_5m,
            input.bbw_z_15m,
            input.adx_14,
            input.choppiness_14,
            input.cvd_delta,
            input.funding_rate,
            input.btc_correlation,
            // Add more features as needed
        ]
    }

    /// Run inference on aligned features
    fn run_inference(&self, features: &[f32]) -> Result<f32, String> {
        // In production, this would use the onnxruntime crate:
        // let session = Session::builder()?.commit_from_file(&self.model_path)?;
        // let outputs = session.run(inputs)?;
        
        // Placeholder: simple logistic function simulation
        let sum: f32 = features.iter().sum();
        let probability = 1.0 / (1.0 + (-sum).exp());
        
        Ok(probability)
    }

    /// Apply Bayesian confidence shrinkage
    fn apply_confidence_shrinkage(
        &self,
        probability: f32,
        base_confidence: f32,
        is_ood: bool,
    ) -> (f32, f32) {
        let shrunk_confidence = if is_ood {
            base_confidence * CONFIDENCE_SHRINKAGE
        } else {
            base_confidence
        };

        // Adjust probability toward prior (0.5) based on confidence
        let adjusted_probability = 0.5 + (probability - 0.5) * shrunk_confidence;

        (adjusted_probability, shrunk_confidence)
    }

    /// Detect out-of-distribution samples
    fn is_out_of_distribution(&self, features: &[f32]) -> bool {
        // Simple OOD detection: check if any feature is extreme
        // In production, this would use Mahalanobis distance or similar
        
        for &feature in features {
            if feature.abs() > 5.0 {
                return true;
            }
        }
        false
    }

    /// Main prediction entry point
    pub fn predict(&mut self, input: &SignalInput) -> Result<MlPrediction, String> {
        // Align features
        let features = self.align_features(input);

        // Validate feature count
        if let Some(ref meta) = self.model_metadata {
            if features.len() != meta.feature_count {
                log::warn!(
                    "Feature count mismatch: expected {}, got {}",
                    meta.feature_count,
                    features.len()
                );
            }
        }

        // Check for OOD
        let is_ood = self.is_out_of_distribution(&features);

        // Run inference
        let raw_probability = self.run_inference(&features)?;

        // Base confidence from model (would come from ONNX in production)
        let base_confidence = 0.75;

        // Apply shrinkage
        let (probability, confidence) = 
            self.apply_confidence_shrinkage(raw_probability, base_confidence, is_ood);

        // Determine if prediction should be rejected
        let rejected = confidence < MIN_CONFIDENCE || probability.abs() < 0.1;

        self.prediction_count += 1;

        Ok(MlPrediction {
            probability,
            confidence,
            rejected,
        })
    }

    /// Get model metadata
    pub fn get_metadata(&self) -> Option<&ModelMetadata> {
        self.model_metadata.as_ref()
    }

    /// Get prediction count
    pub fn get_prediction_count(&self) -> u64 {
        self.prediction_count
    }

    /// Check if model needs recalibration
    pub fn needs_recalibration(&self, max_age_days: i64) -> bool {
        if let Some(ref meta) = self.model_metadata {
            let current_time = chrono::Utc::now().timestamp();
            let age_seconds = current_time - meta.calibration_date;
            let age_days = age_seconds / (24 * 3600);
            age_days > max_age_days || meta.brier_score > 0.22
        } else {
            true
        }
    }
}

/// Batch inference processor
pub struct BatchInference {
    inference: MlInference,
    batch_size: usize,
}

impl BatchInference {
    pub fn new<P: AsRef<Path>>(model_path: P, batch_size: usize) -> Self {
        BatchInference {
            inference: MlInference::new(model_path),
            batch_size,
        }
    }

    /// Process batch of inputs
    pub fn predict_batch(&mut self, inputs: &[SignalInput]) -> Result<Vec<MlPrediction>, String> {
        let mut predictions = Vec::with_capacity(inputs.len());

        for input in inputs {
            let pred = self.inference.predict(input)?;
            predictions.push(pred);
        }

        Ok(predictions)
    }
}
