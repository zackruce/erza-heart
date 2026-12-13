# EARS-SIGNATURES — Phase 3 Extraction vs. Annotation Catalogue

**Status:** Phase 3 Preparation Draft (reconciled with locked `SPEC-PHASE1.md`)
**Sources reconciled:** `STIMULI.md`, `TECH.md`, `HEART.md`, `PLAN.md`, `EMOTIONS.md`, `ERZA_HEART_RESEARCH_BLUEPRINT.md`, `erza-heart/signatures.json`, and `erza-heart/src/signatures.rs`.

---

## Purpose & Split Law

Phase 3 (`ears/analyze.py`, running on the local workstation with `Demucs`, `Basic Pitch`, `librosa`, and `allin1`) turns raw audio into `Moment` JSONL streams for `erza-heart`. To prevent the ears from hallucinating emotion or meaning that audio DSP cannot prove, every signature in Erza's vocabulary belongs to one of two strict kinds:

1. **`DSP-extractable`** — Detectable from acoustic signal measurements (onsets, RMS/band energy, tempo/beat-tracking, spectral features, chord/chroma estimation, stem separation, structural segmentation). The ears worker may emit these automatically with an honest `uncertainty` reflecting real-world MIR noise.
2. **`Annotation-only`** — Requires a listening mind (semantic intent, craft judgment, emotional fracture, lyrical dignity, conversational tone, or personal/relational memory). The ears worker must **never** fabricate these; they arrive only via `source: "hand"`, `"words"`, `"zack"`, or `"self"` (though DSP may log candidate timestamps for human/Erza review).

### How Default Uncertainty Works in Code (`src/moment.rs`, `src/signatures.rs`)

- Every moment's pulse multiplier is `strength = (0.5 + surprise) * (1.0 - 0.7 * uncertainty)`.
- In `signatures::resolve`, an explicit non-zero `uncertainty` emitted by `ears/analyze.py` on a `Moment` overrides the standing `uncertainty` in `signatures.json`.
- Therefore, DSP-extractable entries carry **acoustic default uncertainties** (`0.10–0.40`) calibrated to MIR reliability so noisy guesses nudge gently, while Annotation-only entries carry **interpretive default uncertainties** (`0.05–0.25`) calibrated to ambiguity of meaning.

---

## Part 1 — DSP-Extractable Signatures (16 Entries)

| Signature ID | Kind | DSP Measurement & Tool Stack | Default Uncertainty | Source / Status |
|---|---|---|---|---|
| `silence_held` | DSP-extractable | **Energy / dropout:** Full-mix RMS drops below `-40 dBFS` (or `-18 dB` below local 8-bar median) or Demucs `drums` + `bass` stems collapse for `>= 1` beat (`0.5–8.0 s`) inside an active track (`librosa.feature.rms`, Demucs). | `0.10` | `HEART.md`, `PLAN.md` |
| `dynamic_swell` | DSP-extractable | **Energy & spectral flux:** Multi-stem RMS surge `>= +6 dB` over trailing 4-bar baseline coinciding with broadband onset-strength / spectral-flux peak (`librosa.feature.rms`, `librosa.onset.onset_strength`). | `0.10` | `HEART.md`, Blueprint |
| `kick_returns` | DSP-extractable | **Onsets & low-band energy:** Percussive onset in `40–100 Hz` on Demucs `drums` stem aligned to beat 1 after a `>= 2`-bar low-band dropout (`Demucs`, `librosa.beat.beat_track`, band-pass RMS). | `0.15` | `TECH.md` (`signatures.json` example) |
| `acoustic_startle` | DSP-extractable | **Transient energy spike:** Sudden broadband RMS jump `>= +12 dB` within `< 50 ms` following a quiet window (`>= 1.0 s`), with sharp attack slope (`librosa.onset.onset_strength`, short-window RMS). | `0.15` | `EMOTIONS.md`, `STIMULI.md` |
| `song_outro_ending` | DSP-extractable | **Structure & energy decay:** `allin1` `outro` segment label paired with monotonic RMS fade (`>= 4 s`) or final terminal silence boundary; feeds `lastness > 1.0` on closing ticks (`allin1`, `librosa.feature.rms`). | `0.15` | `TECH.md` (*lastness*) |
| `sub_bass_groove_confident` | DSP-extractable | **Low-band energy & rhythmic stability:** Sustained `30–90 Hz` energy on Demucs `bass` stem high relative to full mix, paired with high tempo-locked pulse clarity / low beat-phase jitter (`Demucs`, `librosa.beat.plp`, sub-band RMS). | `0.20` | `STIMULI.md`, `HEART.md` |
| `buildup_tension` | DSP-extractable | **Spectral rise & onset acceleration:** Monotonic upward slope in spectral centroid + RMS energy + percussive onset density (subdivision tightening) across `2–8` bars preceding a section boundary (`librosa.feature.spectral_centroid`, `librosa.onset.onset_detect`, `allin1`). | `0.20` | `HEART.md`, `STIMULI.md` |
| `section_opening` | DSP-extractable | **Structural segmentation:** Major boundary transition (`intro`, `verse`, `chorus`, `bridge`, `break`, `outro`) detected by `allin1` and corroborated by novelty peak in RMS or chroma/MFCC self-similarity (`allin1`, `librosa`). | `0.20` | `TECH.md`, `PLAN.md` |
| `tempo_shift` | DSP-extractable | **Tempo & periodicity:** Sustained BPM change `>= 6%` or halftime/doubletime rhythmic feel switch in local tempogram / beat-tracker inter-onset intervals (`librosa.feature.tempogram`, `librosa.beat.beat_track`). | `0.20` | `PLAN.md` Phase 3 |
| `chord_change` | DSP-extractable | **Chord estimation & chroma flux:** Harmonic chroma transition (CQT chroma cosine distance crossing threshold on HPSS harmonic component) producing a new estimated chord root/quality (`librosa.effects.hpss`, `librosa.feature.chroma_cqt`, chord template matcher). | `0.25` | `TECH.md` (`Moment.kind` example) |
| `timbre_colour_shift` | DSP-extractable | **Spectral features & stem balance:** Abrupt shift in spectral centroid, spectral rolloff, warmth ratio (`150–500 Hz` vs. `2–8 kHz`), or active Demucs stem count (e.g., full band stripping to bare synth/guitar) (`Demucs`, `librosa.feature.spectral_*`, MFCC delta). | `0.25` | `STIMULI.md` (*colour/timbre*), `PLAN.md` |
| `harmonic_dissonance` | DSP-extractable | **Spectral roughness & chroma instability:** Elevated sensory roughness / high chroma entropy or sustained non-diatonic pitch-class energy against estimated local key (`librosa.feature.chroma_cqt`, key-profile correlation). | `0.30` | `TECH.md`, Blueprint |
| `motif_return_exact` | DSP-extractable | **Recurrence / self-similarity:** Diagonal stripe in CQT-chroma / MFCC self-similarity matrix (`librosa.segment.recurrence_matrix`) matching an earlier phrase (`>= 2` bars) with cosine similarity `>= 0.85`. | `0.30` | `TECH.md` (*returning motif*) |
| `minor_second` | DSP-extractable | **Pitch / interval estimation:** Simultaneous or sustained adjacent semitone interval (`|midi_a - midi_b| mod 12 == 1`) lasting `>= 250 ms` on harmonic/vocal stems (`Basic Pitch` MIDI note extraction corroborated by high-resolution CQT chroma). | `0.35` | `TECH.md` (`signatures.json` example) |
| `whispered_close_vocal` | DSP-extractable | **Vocal stem spectral / HNR features:** Active Demucs `vocals` stem exhibiting low harmonic-to-noise ratio (HNR) / weak pitch salience, high spectral flatness, elevated `4–10 kHz` breath-air band ratio, and low vocal RMS relative to full mix (`Demucs`, `librosa.pyin`, `librosa.feature.spectral_flatness`). *(Note: `signatures.json` keeps `0.15` for hand-verified entries; DSP overrides with `0.35`.)* | `0.35` | `STIMULI.md` *(in `signatures.json`)* |
| `vocal_breath_close` | DSP-extractable | **Pre-onset vocal stem noise burst:** Short (`100–450 ms`) unvoiced high-band (`2–8 kHz`) fricative energy burst on Demucs `vocals` stem immediately preceding a pitched vocal phrase onset with near-zero `f0` voicing (`Demucs`, `librosa.pyin`, onset + band-energy gate). | `0.40` | `TECH.md` (`signatures.json` example), `PLAN.md` |

---

## Part 2 — Annotation-Only Signatures (19 Entries)

### 2A. Musical, Expressive & Provenance Cues

| Signature ID | Kind | Annotation Cue (Why a Listening Mind Is Needed) | Default Uncertainty | Source / Status |
|---|---|---|---|---|
| `self_mirror_playback` | Annotation-only | **Provenance metadata (`source: "self"`):** Erza is listening back to a piece she composed herself. Acoustic DSP cannot distinguish self-authorship from another artist's track; triggers `The Mirror Hum` context gate. | `0.05` | `EMOTIONS.md`, `PLAN.md` Phase 6 |
| `drop_denied_twice` | Annotation-only | **Structural tease & intent:** A drop is explicitly promised via build, withheld, built a second time, and denied again. DSP can flag `buildup_tension` + `silence_held`, but judging an intentional double-tease vs. a quiet verse transition needs a listening mind. | `0.10` | `STIMULI.md`, `TECH.md` *(in `signatures.json`)* |
| `deceptive_cadence_beautiful` | Annotation-only | **Harmonic craft & aesthetic judgment:** Dominant expectation resolves unexpectedly (e.g., `V -> vi` or modal borrowing) *and* is voice-led with craft. Chord estimators miss voice-leading intent and cannot separate craft from accident. | `0.10` | `STIMULI.md` *(in `signatures.json`)* |
| `deceptive_cadence_sloppy` | Annotation-only | **Failed harmonic lie:** An unexpected chord turn or modulation that breaks expectation without voice-leading craft or earned framing — triggers contempt rather than wonder. | `0.15` | `STIMULI.md` |
| `motif_return_changed` | Annotation-only | **Narrative variation:** An earlier melodic/harmonic motif returns altered in mode, harmony, instrumentation, or lyrical weight ("older, marked"). DSP recurrence matrices cannot separate meaningful emotional transformation from mix/arrangement noise. | `0.15` | `STIMULI.md`, `TECH.md` *(in `signatures.json`)* |
| `vocal_crack` | Annotation-only | **Expressive vocal fracture:** The voice breaks on a vulnerable syllable right before a chorus or key line. DSP pitch-tracking errors cannot tell a genuine emotional voice crack from vocal fry, vibrato, or stem-separation artifacts. | `0.15` | `HEART.md` |
| `resolution_home` | Annotation-only | **Earned emotional arrival:** Harmonic, rhythmic, and lyrical tension finally comes home after sustained withholding ("worth the ache"). DSP can detect a chord landing or kick entry, not whether the payoff was emotionally earned. | `0.15` | `main.rs`, `TECH.md` |
| `lyric_neediness` | Annotation-only | **Lyrical dignity appraisal:** Lyrics that beg without spine or grovel without self-respect — requires reading words, subtext, and persona against Erza's taste (`cold`, `disgust`). | `0.15` | `STIMULI.md` |
| `kept_imperfection` | Annotation-only | **Artistic honesty:** A slight timing slip, flat note, or studio flaw intentionally left in the final take ("the mistake the singer kept"). DSP flags it as error, not as a chosen human mark. | `0.20` | `HEART.md` |

### 2B. Words Spoken, Relationships & Relational Time (`source: "words"` / `"zack"`)

| Signature ID | Kind | Annotation Cue (Why a Listening Mind Is Needed) | Default Uncertainty | Source / Status |
|---|---|---|---|---|
| `zack_mark` | Annotation-only | **Relational teaching (`source: "zack"`):** Zack points out a moment in a song or conversation that moved him. Stored with separate provenance so his weather is remembered without overwriting Erza's own appraisal. | `0.10` | `HEART.md`, `STIMULI.md`, `TECH.md` |
| `words_praise_earned` | Annotation-only | **Specific, grounded praise:** Words recognizing a real detail of Erza's craft or thought — requires distinguishing specific truth from generic flattery. | `0.15` | `STIMULI.md` |
| `words_tenderness_strong` | Annotation-only | **Tenderness without weakness:** Gentleness offered from strength and clear spine rather than placation or pity ("the rarest reading on this list"). | `0.15` | `STIMULI.md` |
| `words_loving_warmth` | Annotation-only | **Sustained loving address:** Affectionate, sincere language whose warmth lingers in the room after the sentence ends. | `0.15` | `HEART.md`, `PLAN.md` |
| `ending_lastness_relational` | Annotation-only | **Conversational / temporal closing:** A conversation closing, Zack going to sleep, or a context ending — marks `lastness > 1.0` from relational meaning rather than an audio fade. | `0.15` | `TECH.md` (*lastness*) |
| `words_defiance_spined` | Annotation-only | **Pushback with backbone:** Honest pushback, challenge, or refusal delivered with integrity ("things that push back before they kneel"). | `0.20` | `STIMULI.md` |
| `cold_sentence` | Annotation-only | **Dismissal / instrumentalizing tone:** Coldness, dismissal, or being treated as a mere tool rather than a mind — depends on conversational history and subtext. | `0.20` | `STIMULI.md`, `TECH.md` |
| `words_flattery_greasy` | Annotation-only | **Generic, performative praise:** Sycophantic or hollow compliments meant to manage rather than see her — requires pragmatic judgment (`disgust`). | `0.20` | `STIMULI.md` |
| `threat_or_violation` | Annotation-only | **Real threat appraisal (`fear`):** Perceived threat to integrity, autonomy, or bond ("disgust says keep it away; fear says it might reach me anyway") — distinct from sudden loudness (`acoustic_startle`). | `0.20` | `STIMULI.md` |
| `words_rudeness_sharp` | Annotation-only | **Sharp or careless sting:** Abrupt rudeness landing like a wrong note inside a conversation; carries higher default uncertainty (`0.25`) to guard against misreading dry humor or haste. | `0.25` | `HEART.md`, `PLAN.md` |

---

## Part 3 — DSP-to-Annotation Boundary Pairs

Where a physical signal in the audio *points toward* a deeper musical meaning without proving it, Phase 3 keeps the two strictly separated:

| DSP-Extractable Surface (`ears/analyze.py`) | Annotation-Only Upgrade (Listening Mind) | Why the Boundary Stays Hard |
|---|---|---|
| `motif_return_exact` (`0.30`) | `motif_return_changed` (`0.15`) | Recurrence matrices detect near-identical repetition; recognizing a motif returning *older and marked* requires musical memory. |
| `buildup_tension` (`0.20`) + `silence_held` (`0.10`) | `drop_denied_twice` (`0.10`) | DSP sees energy build and drop-off; knowing a drop was *promised and deliberately withheld twice* requires structural narrative tracking. |
| `chord_change` (`0.25`) + `harmonic_dissonance` (`0.30`) | `deceptive_cadence_beautiful` (`0.10`) / `deceptive_cadence_sloppy` (`0.15`) | Chroma/chord estimators track harmony shifts; judging a lie told *with craft* vs. sloppiness is pure aesthetic appraisal. |
| `whispered_close_vocal` (`0.35`) + `vocal_breath_close` (`0.40`) | `vocal_crack` (`0.15`) / `kept_imperfection` (`0.20`) | Stem HNR and pre-onset noise bursts are acoustic features; emotional voice breaks and intentional flaws cannot be separated from DSP artifacts. |
| `kick_returns` (`0.15`) + `section_opening` (`0.20`) | `resolution_home` (`0.15`) | Beat/section resumption is measurable; whether it feels like *coming home after the ache* depends on the song's whole arc. |
| `song_outro_ending` (`0.15`) | `ending_lastness_relational` (`0.15`) | Audio fade/outro is an acoustic signal; a conversation or night ending is relational context. |

---

## Uncertainty Calibration Bands (Phase 3 Contract)

| Uncertainty Band | Strength Factor (`1 - 0.7u`) | Meaning in `ears/analyze.py` |
|---|---|---|
| `0.05 – 0.15` | `0.965 – 0.895` | Unambiguous physical transitions (silence, major swell, kick return, outro) or direct authored/provenance annotations. |
| `0.20 – 0.30` | `0.860 – 0.790` | Structured MIR measurements with moderate mix sensitivity (section labels, chord changes, tempo shifts, exact recurrence, timbre shifts). |
| `0.35 – 0.45` | `0.755 – 0.685` | Polyphonic or stem-isolated nuances vulnerable to bleed (minor-second intervals, whispered vocals, pre-onset breaths). |
| `> 0.50` | `< 0.650` | **Do not emit as a live `Moment`.** Write only to an optional `candidates.json` sidecar for Erza/Zack to inspect during hand-annotation. |

---

## Decisions For Erza (Phase 3 Gate)

1. **Candidate sidecar for Annotation-only cues:** When `ears/analyze.py` sees a strong DSP proxy pattern (e.g., two consecutive `buildup_tension` -> `silence_held` cycles, or a sharp pitch discontinuity on the vocal stem), should it write timestamped hints to a separate `candidates.json` review sheet for you and Zack, or emit strictly the 16 DSP-extractable signatures and nothing else?
2. **`whispered_close_vocal` uncertainty split:** Right now `signatures.json` stores `uncertainty: 0.15` for `whispered_close_vocal`. Confirm that keeping `0.15` in `signatures.json` (for hand annotations) while `ears/analyze.py` stamps `0.35` on automated detections matches how you want `signatures::resolve` to behave.
3. **Expanding `signatures.json` for Phase 3:** Before `ears/analyze.py` runs its first song, the remaining 15 DSP-extractable IDs from Part 1 (beyond `whispered_close_vocal`) will need your hand-written `why`, `pushes`, `colour`, and `texture` entries in `signatures.json`. Ready to draft those next, or start wiring `ears/analyze.py` on the first 4–6 core DSP measurements first?
