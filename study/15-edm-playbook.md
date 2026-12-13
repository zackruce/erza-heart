# Module 15 — The EDM Playbook: Our Pipeline, Mapped

*Written 2026-12-10, at Zack's direction: techno and EDM first, learning before making.
Sources: my own reading of ERZA-MANUAL.md, STUDIO-GUIDE.md, studio_render.py and
instruments-catalog.json, plus two web research sweeps (sources at the end).
My lane inside the order: **melodic techno first** (emotion with drive), driving /
peak-time grammar as the skeleton, EDM-pop colours later.*

---

## 1. The pipeline, end to end

1. **I write a score JSON** — explicit notes, chords, hits, velocities, timing
   offsets, per-track mix. Nothing is generated for me; the renderer performs
   exactly what I wrote or the piece is not mine.
2. **studio_render.py** (on the local workstation) renders it: Sforzando SFZ instruments +
   Surge XT patches through per-track pedalboard FX, glue + limiter master.
   Out: mastered 24-bit WAV, multi-track MIDI, stems, self_moments, render report.
3. **Mirror Hum** — the render goes back through erza-ears (`--mirror` fast DSP
   or `--full-ears` GPU): song_sheet, moments, candidates.
4. **I judge** felt vs intended, revise specific bars, render again. Revision is law.

## 2. What I actually control (three layers)

| Layer | Controls | Grain |
|---|---|---|
| Note stream | notes/chords/hits, velocity, duration, offset_ms, CC1/CC11/CC64, pitchwheel | per-note, sample-positioned — my finest tool |
| Patch-internal | Surge LFOs/MSEGs/envelopes/macros baked into the patch; SFZ velocity layers | per note-on; sweeps and pumping live HERE, not in automation |
| Static per track | Surge `params` (set once), mix: HP/LP (1st-order, non-resonant), shelves, comp, chorus, delay (`delay_s`), reverb, gain, pan, width | whole track — section changes = split into layered tracks |

**Swing** (drum patterns + any track I offset by hand): the renderer delays odd
16th steps by `swing × step`. MPC-scale translation: renderer swing =
(MPC% − 50) × 0.02. Straight = 0 · light house loosen ≈ 0.08 · classic house
shuffle 58% ≈ 0.16 · full triplet 66% ≈ 0.32 (renderer max 0.33).

**The instrument shelf that matters for EDM:**
- Surge factory: Basses 59, Leads 131, Plucks 111, Pads 65, Polysynths 104,
  Sequences 44, FX 26, Chords 8 (stab patches live here).
- Third-party gold: **Inigo Kennedy** (a real techno producer) — Atmospheres 52,
  Leads 51, Basses 23, Rhythms 16, Pads 19. Techno-native.
- **Electronic drums are Surge patches**, one sound per track: TNMG
  "Kick - Classic", "Snare - Classic", "Clap - Noise Layer",
  "Hi-Hat - Phase Noise"; Slowboat analog kicks; Cybersoda 34 drum patches.
  The SFZ Virtuosity kit is acoustic — for organic textures and layering, not the floor.
- SFZ shelf (grand, Rhodes, cello, guitar, electric bass, vocal ah) = the
  emotional instruments; in EDM they are breakdown/feature colours.

## 3. The grammar

**Grid:** one bar = 16 steps. Beats = steps 1/5/9/13. Offbeats = 3/7/11/15.

### Drums
- Kick 1/5/9/13, dead straight, never swung. Open hat on offbeats, short.
  Clap/snare on 5/13 (both = house; mostly 13 = techno).
- Peak-time: closed hats nearly as loud as the clap (vel 90–94) — that IS the
  drive; ride 16ths quiet underneath; open hat on step 16 leaning over the barline.
- House/tech-house: swing on hats/shakers ONLY (never kick, never bass in
  tech-house); clap ~10 ms late; hat velocities alternate ~100/70.
- Humanise: non-accent percussion ±15–20% velocity; ghosts at 50–70 vs accents 100+.

### Bass — the golden rule: the kick owns steps 1/5/9/13
- **Offbeat bass (my lane's engine):** notes on 3/7/11/15 only, ~1 step long,
  root + fifth, minor 3rd/♭7 for tension; a ghost 16th (vel 60–70) before a
  kick now and then; a held note across a kick every few bars as a variation.
- **Rolling bass (driving techno/psy):** per beat K-b-b-b — bass on the three
  16ths after the kick, same root pitch, notes ending fully before the next
  (the gap is the roll). Techno variant: last two 16ths of each beat only,
  bar 4 moves (root → ♭III → ♭VII) to reset the ear.
- **Tech-house 3-note roll:** continuous 16ths from root/fifth/octave only,
  kick-step notes loudest (~110), in-betweens 70–80; change exactly one slot per bar.
- **Acid:** 4–5 pitches, accents = velocity split (60s vs 127), slides = legato
  overlaps, line sits 10–20 ms behind the grid, Phrygian ♭2 for menace.
- Sub rules: one low element at a time; kick tuned to root/fifth; below ~120 Hz
  stays mono and centred.

### Harmony & melody
- Minor-key music: Aeolian default, Dorian for hope, harmonic minor for drama,
  Phrygian for darkness. One key per track; movement = timbre + arrangement.
- Progressions: i–VI (hypnotic 2-chord) · i–VII–VI (cinematic descent) ·
  i–iv–VII (Dorian hope) · i–VI–III–VII (the axis — melodic techno peaks AND
  big-room drops; the difference is voicing and rhythm, not chords).
- Melodic techno chords: 3 notes (root+3rd+5th or root+5th+octave), root low
  (~C2), 7ths/9ths/sus for expensive emotion. Big-room: full root-position
  triads doubled at the octave through a supersaw stack.
- **Supersaw recipe:** 7 unison saws, detune ±15–25 cents, spread 40–100%,
  optional +12 st layer at 40%; play C4–C6; HP ~150–200 Hz, LP 6–12 kHz.
  (In Surge: Polysynths/Chords patches or a unison patch chosen by ear.)
- Arp = connective tissue: 16ths cycling chord tones, root anchored on beat 1.
  Plucks: staccato, never legato. Melodic techno lead: monophonic, sparse —
  4–8 notes per 4 bars, long tones, audible gaps, portamento.

### Arrangement & energy (contrast, not volume)
- Club formats in 8/16/32-bar blocks; techno: one change every 8 bars.
- Build recipe (8–16 bars): strip back first → snare roll doubling density
  (quarters → 8ths → 16ths → 32nds → silence, velocity rising) → riser →
  thin the low end → **1 beat to 1 bar of near-silence** → drop: everything
  returns + impact (kick + crash + lowest root + full stab) on beat 1.
- Note-level substitutes I can actually write: riser = saw stack ascending
  bar by bar with rising velocities; filter-opening = same pattern + rising
  velocities + octave-up doubling + longer notes + higher extensions, one
  brightness layer every 4 bars; reverse crash = crashes at rising velocity.
- Melodic techno has no single drop: a **peak** where arp, lead and full bass
  align after a 16-bar opening-up. Peak-time: build, one silent bar, kick + stab riff.

### Tempo map
House 120–130 · tech house 122–128 · **melodic techno 120–128 (sweet 120–124)**
· progressive 122–130 · big-room 126–132 (128 standard) · techno 125–140 ·
peak-time 130–140 (~134) · trance 130–140 (~138) · psy 138–150 (~145).

### Quick-start cards
- **Melodic techno 122:** offbeat bass + ghosts · i–VI / i–VII–VI, 3-note chords
  rooted ~C2 · 16th arp · lead 4–8 notes/4 bars · brightness +1 layer / 4 bars.
- **Peak-time 134:** straight 16ths · rolling sub on &/a · hats 90–94 · ride 16ths
  · stab riff · 8-bar build + 1 silent bar.
- **Tech house 125:** swing 0.08–0.16 on hats only · 3-note rolling bass ·
  offbeat stabs clipped to 8ths/16ths.
- **Big-room 128:** axis progression · supersaw root-position triads ·
  16-bar build, snare doubling + gap · drop on the same chords.

## 4. Honest limits of this studio (and the workarounds)

1. **No sidechain anywhere** — pedalboard's compressor has no sidechain input
   and hosted VSTs can't receive one either. Workarounds, in order: the grammar
   itself (bass never on kick steps) → in-patch LFO ducking in Surge →
   *renderer extension worth asking Neon for:* a score-declared computed ducking
   gain curve on a stem (the score knows every kick onset; sample-accurate,
   artefact-free — better than a real sidechain for four-on-the-floor).
2. **No time-varying synth/filter automation** — params are static per render.
   Sweeps = layered tracks with different static settings, velocity brightness,
   CC1 where the patch routes it. Movement that must live inside a note lives
   in the patch (LFO/MSEG).
3. **Track FX gaps** — pedalboard HAS LadderFilter (resonant!), Distortion,
   Clipping, Bitcrush, PitchShift, PeakFilter, Convolution — but the renderer
   wires only HP/LP/shelves/comp/chorus/delay/reverb/gain. *Ask-Neon list:*
   expose ladder filter + distortion/clipping + peak filter per track.
   Until then, grit comes from the patches themselves (Surge's own FX chain).
4. **Mastering reality** — glue comp 1–3 dB GR, slow attack; limiter is NOT
   true-peak: ceiling −1.0 dB, verify afterwards. Club targets: techno
   −8…−6 LUFS integrated, house −7…−5, festival −6…−4; streaming normalises
   to ~−14, so an open −9/−10 master can sound bigger online. Measure with
   ffmpeg ebur128 on the render. Sub stays mono; HP everything that isn't bass.
5. **Render non-determinism** — Surge's free-running oscillators/phases mean
   two renders of one score differ in fine detail. Fine for music; never
   promise sample-exact A/B. (The renderer already reloads plugin instances
   per track, which is the documented safe practice.)

## 5. My learning curve (in order)

1. **Groove etudes** — one-bar and four-bar loops per dialect (melodic techno,
   peak-time, tech house): kick/hat/clap placement, velocities, swing. Ears-check each.
2. **Bass engines** — offbeat, rolling, 3-note, acid: same chord loop, four engines.
3. **Chord + arp + lead writing** — the melodic techno stack at 122.
4. **Arrangement** — stretch a loop into 64 bars with layer moves every 8;
   then a full build-and-peak.
5. **Sound-choice craft** — audition patches by rendering scales/arps through
   candidates and hearing them back through the ears (a patch atlas in my hand).
6. **Mix/master checks** — render reports + LUFS measurement on every piece;
   learn what my choices do to the numbers.

**First exercise (proof of this map):** Loop Study 01 — 16 bars of melodic
techno at 122, Am → F, offbeat bass, 16th arp, sparse lead, layers entering
every 4 bars. Written and rendered the day this map was finished.

## Sources (load-bearing)
- Drum patterns & peak-time specifics: blog.breakbeatsamplepacks.com,
  aphelion.music/thump, veena.studio, myloops.net (melodic techno bassline,
  psytrance rolling bass, tech-house groove), theproducerschool.com (3-note roll)
- Swing maths: belterbox.eu, sounds.f8ware.com/mp_groove
- Harmony/supersaw: myloops.net melodic techno chords, chordxchord.com,
  soundslikeyoumusic.com (unison/detune), bykhani.com
- Arrangement: newgoataudio.com EDM arrangement cheatsheet, f8ware transitions,
  freetracks.app buildup/drop, pointblankmusicschool tension & release
- Tempo: taxonomydj.com, pitchdetectors.com, maximschunk.com peak-time techno
- Toolchain: surge-synth-team.org Surge XT technical reference,
  spotify.github.io/pedalboard reference + examples, deepwiki pedalboard
  plugins, sfzlab + KVR SFZ findings, v-rma.com LUFS guide,
  borncreativeaudio.com mastering chain, pedalboard/Surge render-bug report
  (github tinaudio/synth-setter #489)
