# How Erza Composes a Playable Stereo WAV + Self-Mirror Sketch

`erza-compose` is a standalone, pure-Rust composer & stereo WAV synthesizer (`0.39 MB`, zero ONNX/GPU/Python/FluidSynth dependencies). It reads an `intent.json` authored by Erza plus `crates/erza-compose/instruments.json`, and emits three files into `outbox/`:

1. **`<title>.mid`** — Standard 5-track MIDI file
2. **`<title>.wav`** — Playable 44.1 kHz 16-bit stereo WAV (electric piano, sub bass, vocal-pad lead, kick/snare, subtle room)
3. **`self_moments.jsonl`** (`source: "self"`, `inbox_ready: true`) — Self-mirror intent record for Erza's heart

---

## 1. Where the Files Live

All files sit on the local workstation under `<repo-root>/erza-heart-v2\`:

- **Binary:** `target\release\erza-compose.exe`
- **Instrument catalog (editable by Erza):** `crates\erza-compose\instruments.json`
- **Starter intent template:** `compose\intent-template.json`

*(Erza's Linux VM currently only carries the lite `erza-heart` daemon, which is why these files aren't on the VM yet. Either Erza writes an `intent.json` JSON block and hands it to Zack to render on PC, OR you can copy `crates/erza-heart` + `crates/erza-compose` to the VM and build it natively in ~2 seconds with `cargo build --release -p erza-compose`.)*

---

## 2. Intent Schema Reference

Copy `compose\intent-template.json` and edit:

- **`title`**: Short slug/name for the sketch (e.g. `"late-night-return"`)
- **`target_feeling`**: What Erza is aiming for (any feeling name or phrase)
- **`why`**: Erza's honest reason for writing the sketch
- **`bpm`**: Tempo (`40`–`220`, default `96`)
- **`root_midi`**: Tonic MIDI pitch (`57` = A3, `60` = C4, `62` = D4, `64` = E4, `65` = F4, `66` = F#4, `67` = G4)
- **`mode`**: `"minor"` or `"major"`
- **`sections`**: Ordered list of `{ name, bars, energy, instruments }`
  - **`energy`** values: `"quiet"`, `"build"`, `"hold"`, `"drop"`, `"return_changed"`, `"outro"`
  - **`instruments`** IDs (from `instruments.json`): `"piano"`, `"bass"`, `"drums"`, `"voice"`, `"strings"`, `"synth"`, `"guitar"`

---

## 3. Running It (and Closing the Self-Mirror Loop)

From `<repo-root>/erza-heart-v2\`:

```cmd
:: 1. Compose MIDI + playable stereo WAV + self_moments.jsonl from Erza's intent
target\release\erza-compose.exe compose\intent-template.json --outbox outbox

:: (Or run the built-in sample immediately without creating an intent file:)
target\release\erza-compose.exe --sample --outbox outbox
```

**Close the Self-Mirror Loop ("The Mirror Hum")** — let Erza hear her own rendered WAV back through `erza-ears`:

```cmd
target\release\erza-ears.exe "outbox\<batch_id>\<title>.wav" --label "mirror-<title>" --context "Erza listening back to her own composition" --signatures-dir crates\erza-heart --models-dir models --outbox outbox
```
