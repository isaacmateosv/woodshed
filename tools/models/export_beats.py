"""Export the Beat This! beat tracker (small version) to ONNX.

Woodshed does everything around the network in Rust (mel spectrogram, chunking, picking the beats,
see crates/woodshed-stems/src/beats.rs); this exports the network for one 30 s chunk.

    python -I export_beats.py CHECKPOINT.ckpt OUT.onnx EXPECTED_SHA256

The checkpoint is the authors' own (MIT licence), verified by SHA-256 before it is loaded, and
loaded as weights only: nothing in it can run. The export is checked against PyTorch.
"""
import hashlib
import inspect
import sys

import numpy as np
import onnxruntime as ort
import torch
from beat_this.model.beat_tracker import BeatThis

src, out, want = sys.argv[1], sys.argv[2], sys.argv[3].lower()
with open(src, "rb") as f:
    digest = hashlib.sha256(f.read()).hexdigest()
if digest != want:
    sys.exit(f"checkpoint SHA-256 is {digest}, expected {want}")

ck = torch.load(src, map_location="cpu", weights_only=True)
known = set(inspect.signature(BeatThis).parameters)
net = BeatThis(**{k: v for k, v in ck["hyper_parameters"].items() if k in known})
net.load_state_dict({k.removeprefix("model."): v for k, v in ck["state_dict"].items()})


class Core(torch.nn.Module):
    def __init__(self, net):
        super().__init__()
        self.net = net

    def forward(self, spect):
        y = self.net(spect)
        return y["beat"], y["downbeat"]


core = Core(net).eval()
torch.manual_seed(0)
x = torch.rand(1, 1500, 128) * 5
with torch.no_grad():
    y = core(x)
    torch.onnx.export(core, (x,), out, input_names=["spect"], output_names=["beat", "downbeat"], opset_version=17, dynamo=False)
z = ort.InferenceSession(out, providers=["CPUExecutionProvider"]).run(None, {"spect": x.numpy()})
gap = max(float(np.abs(a.numpy() - b).max()) for a, b in zip(y, z))
print("onnxruntime vs PyTorch, max difference:", gap)
assert gap < 1e-3, gap
with open(out, "rb") as f:
    data = f.read()
print(f"{out}: {len(data)} bytes, SHA-256 {hashlib.sha256(data).hexdigest()}")
