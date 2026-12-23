# Scores clips read by the Mac's voice with ONNX Runtime, as Pipecat runs the model, and writes
# what crates/core/examples/turn_compare.rs needs to check Numo's run against it. Needs
# onnxruntime and numpy; Python 3.15 has no onnxruntime yet, so use the Mac's own python3:
#   /usr/bin/python3 -m venv /tmp/ortenv && /tmp/ortenv/bin/pip install onnxruntime numpy
#   /tmp/ortenv/bin/python scripts/turn-reference.py /tmp/clips
#   cargo run --release -p numo-core --example turn_compare -- /tmp/clips
import importlib.util, os, subprocess, sys, wave
import numpy as np, onnxruntime as ort

here = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("ref", os.path.join(here, "turn-features.py"))
ref = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ref)
model = os.path.join(here, "..", "crates", "core", "models", "smart-turn-v3.2-cpu.onnx")
folder = sys.argv[1]
os.makedirs(folder, exist_ok=True)

PHRASES = [
    "Can you tell me what you think about this code?", "What changed?", "Make a report.",
    "Rename the receipts by month, please.", "Yeah, do both.", "I want you to review the code, and",
    "So, the thing I was talking about", "I was thinking, uh", "Can you check the", "Rename the receipts by",
]
LEVELS = {"all": ort.GraphOptimizationLevel.ORT_ENABLE_ALL, "none": ort.GraphOptimizationLevel.ORT_DISABLE_ALL}
sessions = {}
for name, level in LEVELS.items():
    options = ort.SessionOptions()
    options.graph_optimization_level = level
    # Pipecat's settings for the "all" run.
    options.execution_mode, options.inter_op_num_threads = ort.ExecutionMode.ORT_SEQUENTIAL, 1
    sessions[name] = ort.InferenceSession(model, options, providers=["CPUExecutionProvider"])

print("onnxruntime", ort.__version__, "  score with all optimizations (Pipecat), and with none")
for n, text in enumerate(PHRASES):
    path = os.path.join(folder, f"p{n}.wav")
    subprocess.run(["say", "--file-format=WAVE", "--data-format=LEI16@16000", "-o", path, text], check=True)
    with wave.open(path) as clip:
        audio = np.frombuffer(clip.readframes(clip.getnframes()), dtype="<i2").astype(np.float32) / 32768
    # 200 ms of quiet after the words, as when a pause is scored.
    audio = np.concatenate([audio, np.zeros(3200, np.float32)])
    with np.errstate(all="ignore"):
        feats = ref.features(audio)
    scores = {name: s.run(None, {"input_features": feats[None]})[0].item() for name, s in sessions.items()}
    audio.astype("<f4").tofile(path + ".audio")
    feats.astype("<f4").tofile(path + ".feats")
    open(path + ".ort", "w").write(f"{scores['all']:.6f}")
    print(f"{scores['all']:.4f}  {scores['none']:.4f}  {text}")
