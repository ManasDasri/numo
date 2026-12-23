// Compares Numo's features and model run with a reference's, on the same audio. The reference
// writes <name>.audio, <name>.feats (little-endian f32) and <name>.ort (its score) per clip.
// cargo run --release -p numo-core --example turn_compare -- <folder>
use numo_core::{features, smart_turn::Model};

fn floats(path: &str) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap();
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect()
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let model = Model::load().unwrap();
    let mut clips: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|entry| entry.ok()?.path().to_str().map(str::to_owned))
        .filter(|path| path.ends_with(".wav"))
        .collect();
    clips.sort();
    println!("clip     features max diff   tract(ours)  tract(theirs)  onnxruntime");
    for clip in clips {
        let audio = floats(&format!("{clip}.audio"));
        let theirs = floats(&format!("{clip}.feats"));
        let ours = features::features(&audio);
        let diff = ours.iter().zip(&theirs).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        let ort: f32 = std::fs::read_to_string(format!("{clip}.ort")).unwrap().parse().unwrap();
        let ours_score = model.complete(&audio).unwrap();
        let theirs_score = model.score_features(&theirs).unwrap();
        let name = clip.rsplit('/').next().unwrap();
        println!("{name:8} {diff:>10.2e}   {ours_score:>14.4}  {theirs_score:>13.4}  {ort:>11.4}");
    }
}
