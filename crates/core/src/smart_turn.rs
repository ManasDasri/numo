//! The end-of-turn model: Smart Turn v3.2 by Daily, BSD 2-Clause (models/README.md). It runs on
//! the CPU in this process, so the turn's sound never leaves the Mac or touches the disk.

use std::sync::Arc;

use sha2::{Digest, Sha256};
use tract_onnx::prelude::*;

use crate::features::{self, FRAMES, MELS};

const MODEL: &[u8] = include_bytes!("../models/smart-turn-v3.2-cpu.onnx");
const SHA256: &str = "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f";

// The loaded model. A call holds it and it's freed when the call ends, since it takes about
// 90 MB, more than the rest of Numo at rest.
pub struct Model(Arc<TypedSimplePlan>);

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Model {
    pub fn load() -> Result<Model, String> {
        // Never run a model that isn't the one checked in.
        if hex(&Sha256::digest(MODEL)) != SHA256 {
            return Err("the end-of-turn model doesn't match its checksum".into());
        }
        let plan = || -> TractResult<Arc<TypedSimplePlan>> {
            tract_onnx::onnx()
                // Its saved shapes fix the batch at 1 in places and leave it open in others.
                .with_ignore_value_info(true)
                .model_for_read(&mut std::io::Cursor::new(MODEL))?
                .with_input_fact(0, f32::fact([1, MELS, FRAMES]).into())?
                .into_optimized()?
                .into_runnable()
        };
        plan().map(Model).map_err(|error| format!("the end-of-turn model didn't load ({error})"))
    }

    // How likely it is that the user has finished, from the turn's 16 kHz sound, 0 to 1.
    pub fn complete(&self, audio: &[f32]) -> Result<f32, String> {
        self.score_features(&features::features(audio))
    }

    // The same, from features already made, so they can be checked against a reference's.
    pub fn score_features(&self, features: &[f32]) -> Result<f32, String> {
        let run = || -> TractResult<f32> {
            let input = Tensor::from_shape(&[1, MELS, FRAMES], features)?;
            let out = self.0.run(tvec!(input.into()))?;
            Ok(out[0].to_plain_array_view::<f32>()?.iter().next().copied().unwrap_or(0.))
        };
        run().map_err(|error| format!("the end-of-turn model failed ({error})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_the_checked_one_and_loads() {
        assert_eq!(hex(&Sha256::digest(MODEL)), SHA256);
        assert_eq!(MODEL.len(), 8_679_182);
        let model = Model::load().unwrap();
        let silence = model.complete(&[0.; 16_000]).unwrap();
        assert!((0. ..=1.).contains(&silence), "{silence}");
    }
}
