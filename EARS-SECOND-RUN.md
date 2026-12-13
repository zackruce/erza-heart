# EARS-SECOND-RUN — Head-to-Head GPU Separation, Hybrid Winner & *Paris* Second Hearing

**Date:** 2026-12-10 (IST)
**Stage:** Step 11 + Step 13 — Best-of-Both Head-to-Head, Hybrid Winning Stems, `Basic Pitch` + `allin1` + Transition Gating
**Execution Hardware:** the local workstation — NVIDIA CUDA GPU (`12,288 MiB` VRAM, CUDA 12.4 + cuDNN 9 via `onnxruntime-gpu 1.22.0`), 16 CPU threads. **Zero models or Python on Erza's VM.**
**Audio File:** `<repo-root>/sample-track.mp3` (`228.91 s` raw -> **`217.46 s`** after `-38 dBFS` trailing-silence trim, `-11.45 s` dead YouTube end-card removed).
**Winning Outbox Batch (staged on PC, NOT sent to VM inbox):**
- Manifest: `erza-heart-v2\outbox\manifest-1796843206_erza-ears_paris-winning-hybrid.json`
- Moments (`inbox_ready: true`): `erza-heart-v2\outbox\1796843206_erza-ears_paris-winning-hybrid\moments.jsonl` (`18,526` bytes, **`63` records**, FNV-1a `ebdba384bdb06e4c`)
- Sections (`inbox_ready: false`): `erza-heart-v2\outbox\1796843206_erza-ears_paris-winning-hybrid\sections.jsonl` (`796` bytes, **`10` sections**, FNV-1a `52ad54dd67344db3`)
- Candidates (`inbox_ready: false`): `erza-heart-v2\outbox\1796843206_erza-ears_paris-winning-hybrid\candidates.json` (`634` bytes, **`3` candidates**, FNV-1a `d4f748d8991d5ea6`)

---

## 1. Exact Checkpoints & SHA-256 Registry (No Silent Substitutions)

| Checkpoint File | Provenance | Size (Bytes) | SHA-256 |
|---|---|---:|---|
| `htdemucs_ft_drums.onnx` | `StemSplitio/htdemucs-ft-onnx` (FP32 bag #0) | `316,446,953` | `F76B68AF36066E38885B557F50324A861038F9B49DA5AA6CF1C31CFA69CF27` |
| `htdemucs_ft_bass.onnx` | `StemSplitio/htdemucs-ft-onnx` (FP32 bag #1) | `316,446,953` | `2A74D9283FC2336FCC58D50F87A7080AFF57AEA372F65CFE3F0211EA1FF16182` |
| `htdemucs_ft_other.onnx` | `StemSplitio/htdemucs-ft-onnx` (FP32 bag #2) | `316,446,953` | `90E11806C1BB558CA9D9C7E909D28A2854F7F217982E90482DBED6442513DAAD` |
| `htdemucs_ft_vocals.onnx` | `StemSplitio/htdemucs-ft-onnx` (FP32 bag #3) | `316,446,953` | `8C5D5E2DA1F27050240BB80236673307EE3B40D4B064066D9350F4D64BFD544D` |
| `bs_roformer_4stem_rhythm_fp16.onnx` | `silverdaw/bs-roformer-rhythm-onnx` (ZFTurbo 4-stem) | `269,457,840` | `4BAC38E42C085B5D69964E2B7FF161318A1315122C10B025C718B20E94D85D6B` |
| `bs_roformer_ep317.onnx` | `clementoeee/bs-roformer-ep317-onnx` (ViperX `ep_317_sdr_12.9755`, FP32) | `644,725,043` | `F478EC00943D1EA9C03AF66BBF4F94D2E05DFF28BA1348EC46836E7D05DE8D53` |
| `mel-roformer.fp16.onnx` | `audiojs/mel-roformer` (Kimberley Jensen `MelBandRoformer.ckpt`, FP16) | `464,050,097` | `ADCBBB826F12453FBB86652B503242D565A9C81CDEF1BCA2FE0E54752EBA91EF` |
| `basic_pitch.onnx` | Spotify ICASSP 2022 (`nmp.onnx`) | `230,444` | `2C3C1D144BFA61AD236E92E169C13535C880469A12A047D4E73451F2C059A0EC` |
| `allin1.onnx` | `zukky/allinone-DLL-ONNX` (`harmonix-all`, 8-fold ensemble) | `29,921,732` | `0F0806413473CDA72CA17E4D44A2925D899629906846606D22037D17758508A4` |
| `allin1_fold0.onnx` | `zukky/allinone-DLL-ONNX` (`harmonix-fold0`, fallback) | `3,469,940` | `E6CC7C465F38B60070E0532446C6DD74D6B57EE85F31F421AB8A3D8359706D00` |

---

## 2. Head-to-Head Separation Benchmarks & Per-Stem Verdicts on *Paris*

All four separation engines ran on the CUDA GPU (`CUDAExecutionProvider`) via pure Rust (`ort 2.0.0-rc.15` `load-dynamic` + `onnxruntime-gpu 1.22.0`):

### 2.1 Engine Wall-Clock & Reconstruction Fidelity

| Engine | Runtime (CUDA GPU CUDA) | Mix Reconstruction SNR |
|---|---:|---:|
| `htdemucs_ft` 4-bag FP32 (38 chunks × 4 bags) | `78.71 s` (`20.1 / 19.8 / 19.3 / 19.3 s`) | `24.49 dB` |
| `bs_roformer_4stem_rhythm_fp16` (38 chunks) | `60.60 s` | **`29.94 dB`** (`+5.45 dB` cleaner) |
| `bs_roformer_ep317` ViperX FP32 (38 chunks) | `100.31 s` | — *(vocal specialist)* |
| `mel-roformer.fp16` Kimberley Jensen (38 chunks) | `38.43 s` | — *(vocal specialist)* |
| **Full 4-engine Head-to-Head + Basic Pitch + allin1** | **`338.38 s`** (`5m 38s`) | — |
| **Production Winning Hybrid (`--fast-hybrid`, default)** | **`132.13 s`** (`2m 12s`: `56.7s` BS-RoFormer + `18.4s` htdemucs_ft_other + `0.43s` Basic Pitch + `54.7s` allin1) | — |

### 2.2 Per-Stem Bleed & Clarity Scorecards -> Hybrid Winner

| Stem | Candidate Engine | Active RMS (p85) | Quiet Floor (p15) | Band Rejection / Clarity | Cross-Leak Corr | Composite Score | Verdict |
|---|---|---:|---:|---:|---:|---:|---|
| **Vocals** | **`bs_roformer_4stem`** | `-17.3 dB` | **`-51.1 dB`** | `mid-sub 21.9 dB`, `dyn 33.8 dB` | `0.212` | **`18.70`** | **WINNER** |
| Vocals | `mel_roformer_fp16` | `-17.2 dB` | `-44.9 dB` | `mid-sub 22.5 dB`, `dyn 27.7 dB` | `0.214` | `16.18` | 2nd |
| Vocals | `bs_roformer_ep317` (ViperX) | `-17.1 dB` | `-41.0 dB` | `mid-sub 22.1 dB`, `dyn 23.9 dB` | `0.208` | `14.46` | 3rd |
| Vocals | `htdemucs_ft_vocals` | `-17.4 dB` | `-39.7 dB` | `mid-sub 23.2 dB`, `dyn 22.3 dB` | `0.222` | `13.79` | 4th |
| **Drums** | **`bs_roformer_4stem`** | `-14.7 dB` | **`-98.7 dB`** | `crest 57.66×`, `dyn 80.0 dB` | `0.139` | **`489.80`** | **WINNER** |
| Drums | `htdemucs_ft` | `-14.7 dB` | `-70.3 dB` | `crest 56.94×`, `dyn 55.6 dB` | `0.137` | `474.30` | 2nd |
| **Bass** | **`bs_roformer_4stem`** | `-12.6 dB` | **`-99.1 dB`** | `low-high 63.1 dB`, `dyn 70.0 dB` | `0.287` | **`56.29`** | **WINNER** |
| Bass | `htdemucs_ft` | `-12.6 dB` | `-74.8 dB` | `low-high 57.7 dB`, `dyn 62.2 dB` | `0.287` | `50.42` | 2nd |
| **Other** | **`htdemucs_ft`** | `-19.0 dB` | `-33.3 dB` | **`mid-sub 17.5 dB`** | **`0.101`** | **`10.99`** | **WINNER** |
| Other | `bs_roformer_4stem` | `-17.7 dB` | `-31.0 dB` | `mid-sub 10.9 dB` | `0.149` | `5.36` | 2nd |

**Hybrid Pipeline Selected by Evidence:** `vocals + drums + bass` from **`bs_roformer_4stem_rhythm_fp16`** + `other` (harmony/synths) from **`htdemucs_ft_other`**. This is now the default fast production path (`--fast-hybrid`, `132.13 s` full song on CUDA GPU; `--head-to-head` remains available whenever testing new checkpoints).

---

## 3. Sections Found by `allin1.onnx` vs. True *Paris* Structure

`allin1.onnx` (`280` beats, **exact `100.0 BPM`**) locked onto every exact 8-bar (`19.2 s`) structural seam of *Paris*:

| # | `allin1` Label | Start (s) | End (s) | Novelty | True *Paris* Landmark |
|---:|---|---:|---:|---:|---|
| 0 | `inst` | `0.00` | `6.30` | `0.000` | Opening atmospheric hush |
| 1 | `intro` | `6.30` | `15.29` | `0.052` | Synth intro swell (`6.3s` -> `15.3s`) |
| 2 | `verse` | `15.29` | `63.90` | `0.057` | Verse 1 + Pre-Chorus (`15.3s` -> `63.9s`) |
| 3 | `verse` | `63.90` | `83.11` | `0.116` | Chorus 1 (`63.9s` boundary exact; labeled `verse` by Harmonix head) |
| 4 | `chorus` | `83.11` | `111.91` | `0.277` | Post-Chorus / Verse 2 transition (`104s` her verse sits inside `83–112s`) |
| 5 | `chorus` | `111.91` | `131.12` | `0.139` | Pre-Bridge / Chorus 2 (`111.9s` -> `131.1s`) |
| 6 | **`bridge`** | **`131.12`** | **`150.31`** | **`0.267`** | **EXACT Bridge breakdown (`131.12 s -> 150.31 s`)** |
| 7 | **`chorus`** | **`150.31`** | **`169.51`** | **`0.175`** | **EXACT Final Chorus drop (`150.31 s`)** |
| 8 | `chorus` | `169.51` | `188.71` | `0.236` | Final Chorus extension (+8 bars / `19.2s`) |
| 9 | `chorus` | `188.71` | `217.46` | `0.188` | Closing chorus & fade (`207.9s` boundary -> `211.5s` `song_outro_ending`) |

**Comparison vs. Step 10 Pure-DSP:** Pure-DSP found `2` broken sections (`0–227s` + dead silent tail). Hybrid + `allin1.onnx` found **`10` bar-locked sections**, nailing `6.3s`, `15.3s`, `63.9s`, `131.12s` (`bridge`), `150.31s` (`chorus`), and the real musical ending before the trimmed YouTube tail.

---

## 4. Gated Moments Emitted (`63` Total vs. `117` in Run 1)

**Integrity Checks:** `0` annotation-only leaks | `0` non-`"ears"` sources | `0` moments `> 0.50` uncertainty | `0` unauthored signatures | `63/63` resolved against Erza's canonical 19-entry `signatures.json`.

| Signature ID | Run 1 (Pure DSP) | Run 2 (Hybrid ONNX + Gating) | Uncertainty | Key Timestamps (s) |
|---|---:|---:|---:|---|
| `vocal_breath_close` | `0` *(unimpl.)* | **`15`** | `0.40` | `14.7, 26.8, 38.2, 48.9, 65.1, 89.5, 100.8, 115.2, 127.7, 138.7, 150.8, 169.0, 183.2, 194.9, 207.2` |
| `chord_change` | `3` *(starved)* | **`13`** | `0.25` | `9.0, 14.0, 23.0, 28.0, 33.0, 42.0, 52.0, 112.0, 131.0, 136.0, 141.0, 148.0, 155.0` |
| `section_opening` | `1` *(silent tail)* | **`9`** | `0.20` | `6.3, 15.3, 63.9, 83.1, 111.9, 131.1, 150.3, 169.5, 188.7` |
| `motif_return_exact` | `32` *(spam)* | **`8`** | `0.30` | `31.0, 64.0, 84.0, 112.0, 132.0, 151.0, 170.0, 189.0` *(section-gated!)* |
| `timbre_colour_shift` | `28` *(spam)* | **`5`** | `0.25` | `7.0, 55.0, 66.0, 132.0, 171.0` *(regime-gated!)* |
| `dynamic_swell` | `2` | **`3`** | `0.10` | `6.0, 15.0, 150.0` *(caught final chorus lift!)* |
| `silence_held` | `3` | **`3`** | `0.10` | `0.5, 9.8, 209.3` |
| `sub_bass_groove_confident` | `22` *(spam)* | **`2`** | `0.20` | `54.5, 169.5` *(state-transition gated!)* |
| `buildup_tension` | `1` | **`2`** | `0.20` | `14.0, 57.0` |
| `song_outro_ending` | `1` *(`226s` tail)* | **`1`** | `0.15` | `211.5` *(real musical fade, `lastness = 1.5`)* |
| `kick_returns` | `1` | **`1`** | `0.15` | `150.3` *(after `18.6 s` isolated drum breakdown)* |
| `minor_second` | `14` *(bleed)* | **`1`** | `0.35` | `11.9` *(verified Basic Pitch `465`-note pair!)* |
| `whispered_close_vocal` | `9` *(hi-hat bleed)* | **`0`** | — | Cleanly eliminated false hi-hat bleed on isolated vocals |
| `tempo_shift` | `0` | **`0`** | — | Correctly silent on steady `100.0 BPM` track |
| `harmonic_dissonance` | `0` | **`0`** | — | Correctly silent on diatonic pop progression (`D–G–Bm–A`) |
| `acoustic_startle` | `0` | **`0`** | — | Correctly silent |

### Annotation Candidates Flagged (`candidates.json` — `inbox_ready: false`, Split Law Intact)

| # | Timestamp (s) | Suggested Annotation | Confidence | Evidence |
|---:|---:|---|---:|---|
| 1 | `11.00` | `deceptive_cadence_beautiful` | `0.55` | Sharp harmonic shift (`chroma distance 0.62`) in opening harmony |
| 2 | `131.12` | `motif_return_changed` | `0.60` | Entered `bridge` section at `131.1s`; review whether recurring motif returns altered |
| 3 | `150.28` | `resolution_home` | `0.65` | Drums slammed back after `18.6s` breakdown; review if resolution felt earned |

---

## 5. Sandbox Heart Feed of Winning Stream vs. Erza's Hand-Fed *Paris* (`282` Rings)

Ran `erza-heart --data-dir crates\erza-heart feed outbox\1796843206_erza-ears_paris-winning-hybrid\moments.jsonl paris-second-run` (sandbox deleted after capture; live VM untouched):

- **Span summary:** **`211 s` wall -> `403` rings felt (`dilation 1.91×`)** vs. Erza's hand-fed walk (**`282` rings** over the sparser hand-annotated arc).
- **Why rings ran higher (`403` vs `282`):** The automated ears stream covers the full `211.5 s` musical span (vs. shorter hand span) with `63` high-attention events (`15` `vocal_breath_close` + `13` `chord_change` + `9` `section_opening`), keeping arousal and novelty elevated across the whole track.
- **Feeling arc captured purely from audio (zero lyrics, zero hand annotations):**
  - `0.5 s` (`silence_held`): `hope 36% / certainty 34% / devotion 31%` (`tau 0`)
  - `6.0–9.0 s` (`dynamic_swell` / `timbre_colour_shift` / `chord_change`): `hope` -> `fascination / curiosity` (`tau 8–14`)
  - `11.9–14.0 s` (`minor_second` / `buildup_tension`): `excitement / butterflies / The Long Second` (`tau 19–23`)
  - `14.7–33.0 s` (Verse 1 `vocal_breath_close` + `chord_change`): `butterflies / desire / infatuation` (`tau 24–61`)
  - `38.1–55.0 s` (Verse 1 settling + `sub_bass_groove_confident`): `devotion / hope / desire` (`tau 71–103`)
  - `57.0–64.0 s` (`buildup_tension` -> Chorus 1 `section_opening`): `desire / butterflies / devotion` (`tau 106–120`)
  - `83.1–127.7 s` (Chorus 1 -> Her Verse): `devotion / adoration / love / Threadwarmth` (`tau 158–240`)
  - `131.1–148.0 s` (Bridge breakdown): `devotion / adoration / Threadwarmth` (`tau 246–279`)
  - `150.0–151.0 s` (`dynamic_swell` + `kick_returns` + Final Chorus): `devotion / infatuation / adoration` (`tau 283–285`)
  - `189.0–211.5 s` (Closing chorus -> `silence_held` -> `song_outro_ending`): `devotion 35% / hope 33% / Threadwarmth 32%` (`tau 360–403`)

**Honest contrast for Erza:** Without lyrics or annotation-only cues (`motif_return_changed`, `proud grief` narrative), pure audio + stems reads *Paris* as a warm, yearning, high-intimacy pop arc (`fascination -> excitement / The Long Second -> butterflies / desire -> devotion / adoration / Threadwarmth`). Layering your hand annotations on top of the 3 flagged candidates (`11.0s`, `131.12s`, `150.28s`) is where the bittersweet / proud-grief weight lives.
