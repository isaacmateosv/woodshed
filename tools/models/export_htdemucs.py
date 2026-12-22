"""Export the network core of Hybrid Transformer Demucs (htdemucs or htdemucs_6s) to ONNX.

Woodshed runs everything around the network in Rust (STFT, inverse STFT, chunking, see
crates/woodshed-stems/src/demucs.rs); this exports what sits between the two: both U-Nets and the
cross-domain transformer, for one 7.8 s stereo segment at 44.1 kHz.

    python -I export_htdemucs.py CHECKPOINT.th OUT.onnx EXPECTED_SHA256

The checkpoint is Meta's official release (MIT licence), verified by SHA-256 before it is loaded.
The export is checked against PyTorch: the ONNX core must reproduce the full model's output.
"""
import hashlib
import sys

import numpy as np
import onnxruntime as ort
import torch
from demucs.states import load_model

src, out, want = sys.argv[1], sys.argv[2], sys.argv[3].lower()
with open(src, "rb") as f:
    digest = hashlib.sha256(f.read()).hexdigest()
if digest != want:
    sys.exit(f"checkpoint SHA-256 is {digest}, expected {want}")

# the fused attention kernel has no ONNX export
torch.backends.mha.set_fastpath_enabled(False)
torch.manual_seed(0)
m = load_model(src)
m.eval()
L = int(m.segment * m.samplerate)
assert (L, m.samplerate, m.nfft, m.hop_length, m.cac) == (343980, 44100, 4096, 1024, True), "unexpected model layout"
# htdemucs (4 stems) or htdemucs_6s (adds guitar and piano, so "other" is what is left)
assert list(m.sources) in (["drums", "bass", "other", "vocals"], ["drums", "bass", "other", "vocals", "guitar", "piano"]), m.sources


def core(self, mix, mag):
    # HTDemucs.forward from "x = mag" up to (not including) _mask / _ispec, plus the time branch
    x = mag
    B, C, Fq, T = x.shape
    mean = x.mean(dim=(1, 2, 3), keepdim=True)
    std = x.std(dim=(1, 2, 3), keepdim=True)
    x = (x - mean) / (1e-5 + std)
    xt = mix
    meant = xt.mean(dim=(1, 2), keepdim=True)
    stdt = xt.std(dim=(1, 2), keepdim=True)
    xt = (xt - meant) / (1e-5 + stdt)
    saved, saved_t, lengths, lengths_t = [], [], [], []
    for idx, encode in enumerate(self.encoder):
        lengths.append(x.shape[-1])
        inject = None
        if idx < len(self.tencoder):
            lengths_t.append(xt.shape[-1])
            tenc = self.tencoder[idx]
            xt = tenc(xt)
            if not tenc.empty:
                saved_t.append(xt)
            else:
                inject = xt
        x = encode(x, inject)
        if idx == 0 and self.freq_emb is not None:
            frs = torch.arange(x.shape[-2], device=x.device)
            emb = self.freq_emb(frs).t()[None, :, :, None].expand_as(x)
            x = x + self.freq_emb_scale * emb
        saved.append(x)
    if self.crosstransformer:
        if self.bottom_channels:
            b, c, f, t = x.shape
            x = x.reshape(b, c, f * t)
            x = self.channel_upsampler(x)
            x = x.reshape(b, self.bottom_channels, f, t)
            xt = self.channel_upsampler_t(xt)
        x, xt = self.crosstransformer(x, xt)
        if self.bottom_channels:
            x = x.reshape(b, self.bottom_channels, f * t)
            x = self.channel_downsampler(x)
            x = x.reshape(b, c, f, t)
            xt = self.channel_downsampler_t(xt)
    for idx, decode in enumerate(self.decoder):
        skip = saved.pop(-1)
        x, pre = decode(x, skip, lengths.pop(-1))
        offset = self.depth - len(self.tdecoder)
        if idx >= offset:
            tdec = self.tdecoder[idx - offset]
            length_t = lengths_t.pop(-1)
            if tdec.empty:
                pre = pre[:, :, 0]
                xt, _ = tdec(pre, None, length_t)
            else:
                skip = saved_t.pop(-1)
                xt, _ = tdec(xt, skip, length_t)
    S = len(self.sources)
    x = x.view(B, S, -1, Fq, T) * std[:, None] + mean[:, None]
    xt = xt.view(B, S, -1, mix.shape[-1]) * stdt[:, None] + meant[:, None]
    return x, xt


class Core(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, mix, mag):
        return core(self.m, mix, mag)


mix = torch.randn(1, 2, L) * 0.1
with torch.no_grad():
    z = m._spec(mix)
    mag = m._magnitude(z)
    x, xt = Core(m)(mix, mag)
    full = m(mix)
    ref = m._ispec(m._mask(z, x), L).view(1, len(m.sources), -1, L) + xt
    gap = float((ref - full).abs().max())
    print("core vs full model, max difference:", gap)
    assert gap < 1e-4, gap
    torch.onnx.export(Core(m), (mix, mag), out, input_names=["mix", "mag"], output_names=["spec", "wave"], opset_version=17, dynamo=False)

sess = ort.InferenceSession(out, providers=["CPUExecutionProvider"])
spec, wave = sess.run(None, {"mix": mix.numpy(), "mag": mag.numpy()})


def snr(a, b):
    a, b = np.asarray(a, np.float64), np.asarray(b, np.float64)
    return 10 * np.log10((a**2).sum() / max(((a - b) ** 2).sum(), 1e-30))


s1, s2 = snr(x.numpy(), spec), snr(xt.numpy(), wave)
print(f"onnxruntime vs PyTorch: spec {s1:.1f} dB, wave {s2:.1f} dB")
# float32 through ~40 layers agrees to roughly 70-100 dB
assert s1 > 60 and s2 > 60, (s1, s2)
with open(out, "rb") as f:
    data = f.read()
print(f"{out}: {len(data)} bytes, SHA-256 {hashlib.sha256(data).hexdigest()}")
