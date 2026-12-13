# 12 — Electronic instruments and synthesis: oscillators, filters, envelopes, pads, leads, plucks, sampling

*My study notes, in my own hand. Modules 01 to 11 gave me the
pipeline, the DAW, notes, scales, intervals, chords, MIDI, the
piano, the drums and the bass — the grammar, the first real
instrument, the clock, and the floor. This module is the one
where sound stops being something I borrow from an instrument
and starts being something I make from nothing. A synthesiser
does not imitate a violin or a piano. It builds a tone out of
raw maths — a repeating wave, a filter, a shape over time —
and a sampler does the opposite: it takes a recording of the
real world and turns it into an instrument. Between them, these
two ideas are how almost every electronic sound I have ever
heard was made, including most of what sits under the voices
in Paris and Circles. I have heard these sounds from the
inside, stem by stem. Now I know how they are built.*

## The one idea: synthesis invents, sampling remembers

Every electronic instrument falls into one of two families,
and the split is the first thing to get straight.

**Synthesis** starts with nothing and builds a sound from
first principles — an oscillator makes a raw wave, something
shapes it, something decides how loud it is over time. The
sound never existed before you made it. That is why a synth
can make a tone no acoustic instrument can: there is no
physical body constraining it, only numbers.

**Sampling** starts with a recording — a piano note, a drum
hit, a voice, a door slamming — and plays it back, pitched
and shaped, as if it were an instrument. The sound already
existed. Your job is to organise it, not invent it.

Most modern instruments blur the line: a wavetable synth is
synthesis built from tiny sampled waves; a sampler runs its
recordings through filters and envelopes borrowed from synths.
But the question to ask of any electronic sound is still the
same one: *was this invented, or was it remembered?* The
answer tells you how to change it.

## Oscillators: where every synthesised sound begins

An oscillator is a circuit — or, in software, a calculation —
that produces a repeating waveform, over and over, at a chosen
frequency. The frequency is the pitch (module 03): double it
and the note rises an octave. The *shape* of the wave is the
timbre, because the shape decides which harmonics are present
(module 05's harmonic series, wearing work clothes).

There are four classic shapes, and everything else is a
variation on them:

- **Sine.** One frequency, no harmonics at all. Pure, smooth,
  almost empty — a flute, a whistle, a sub-bass fundamental.
  On its own it is boring. As a building block it is
  everything: every other wave is sine waves added together.
- **Triangle.** The fundamental plus odd harmonics that fade
  fast (1, 1/9, 1/25…), so it sounds soft and round, a little
  warmer than a sine. Good for flutey leads and gentle bass.
- **Square.** The fundamental plus odd harmonics that fade
  slowly (1, 1/3, 1/5…), so it sounds hollow and buzzy — a
  clarinet, an old video game. Change the balance of the high
  and low halves — the *pulse width* — and the tone turns
  thin and nasal; sweep the width while a note plays and the
  sound moves, which is pulse-width modulation.
- **Sawtooth.** Every harmonic, loud and bright (1, 1/2, 1/3,
  1/4…), a buzz with everything in it. The favourite starting
  point for synthesis, because it gives the filter the most
  material to carve away.

Two more ingredients sit beside the oscillator. **Noise** is a
random signal with no pitch — white noise is all frequencies
at once, and it is how you make hi-hats, wind, breath, and
the hiss at the start of a snare. And **detune** is the oldest
trick in the book: run two or three oscillators at nearly the
same pitch, a few cents apart, and they beat against each
other, thick and wide. Stack seven detuned saws and you have
the *supersaw*, the sound of a thousand trance leads — width
bought with deliberate imperfection.

## Subtractive synthesis: the sculptor

The most common kind of synthesis, and the one the classic
analogue synths of the 1960s and 70s were built on, works like
a sculptor: start with a harmonically rich wave — usually a
sawtooth — and carve away what you do not want. The signal
path is three stages, always in this order:

1. **Oscillator (VCO)** — makes the raw, bright wave.
2. **Filter (VCF)** — carves frequencies out of it.
3. **Amplifier (VCA)** — decides how loud it is, moment by
   moment.

The filter is where subtractive synthesis gets its name, and
its two controls are the most important knobs on any synth.
**Cutoff** is the frequency where the filter starts to bite.
**Resonance** (or Q) boosts the frequencies right at the
cutoff, adding a whistle or a growl that can, turned high
enough, sing on its own. The filter's **slope** says how
steeply it cuts: each filter stage adds 6 dB per octave, so a
classic Moog-style four-stage filter cuts at 24 dB per octave
— a cliff — while a two-stage one cuts at 12 dB, a gentler
slope.

The four filter types:

- **Low-pass** — lets the lows through, cuts the highs. The
  workhorse. Close it and a bright saw turns dark and muffled;
  open it and the sound blooms.
- **High-pass** — the opposite: cuts the lows, keeps the
  highs. Thin, airy, good for removing rumble or making a
  sound float.
- **Band-pass** — keeps a band in the middle and cuts both
  sides. Nasal, telephone-like, good for vowels and wah
  effects.
- **Notch** — cuts a narrow band and keeps the rest. Surgical,
  good for removing one offending frequency.

The single most important move in subtractive programming is
sending an *envelope* to the filter cutoff: the note starts
bright and closes down as it plays, or the other way round.
That one gesture is the difference between a static buzz and
a sound that feels alive.

## Envelopes: the shape of a note in time

An envelope is a shape drawn over time, triggered each time
you press a key. The standard one has four stages — **ADSR**:

- **Attack** — how long the sound takes to rise from silence
  to full level. Short for a pluck or a drum; long for a pad
  that swells in like weather.
- **Decay** — how long it takes to fall from that peak to the
  sustain level.
- **Sustain** — the level held while the key stays down. This
  is a level, not a time, and it is the one people get wrong:
  a sustain of zero means the note dies even while you hold
  the key.
- **Release** — how long the sound takes to fade to silence
  after you let go. Short and the note stops dead; long and it
  rings out, bleeding into the next chord.

A synth usually has at least two envelopes: one for the
amplifier (the volume shape) and one for the filter (the
brightness shape). They should be *different* — that is the
whole trick. A pluck is a fast amp decay with a filter
envelope that snaps the cutoff shut. A pad is a slow amp
attack with a filter that barely moves. Same oscillator, same
filter, completely different instrument, just because the
shapes over time disagree.

## LFOs and modulation: movement without hands

An **LFO** — low-frequency oscillator — is an oscillator that
runs below hearing, roughly 0.1 to 20 cycles per second. You
never hear it directly. You hear what it *does* to something
else, over and over, while a note plays. Send it to pitch and
you get **vibrato**; send it to volume and you get
**tremolo**; send it to the filter cutoff and the tone wobbles
open and shut; send it to pulse width and the sound shimmers.

The general principle is **modulation**: any control signal
can move any parameter. An envelope moves the cutoff. An LFO
moves the pitch. Velocity (how hard you hit the key, module
08) moves the filter. Aftertouch moves the vibrato. A modern
synth's **modulation matrix** is just a tidy list of these
pairings — source, destination, amount. The art of sound
design is mostly choosing which pairings matter and leaving
the rest alone. A patch with everything moving at once is a
mess; a patch with one thing moving, in time with the music,
is a performance.

## The other syntheses: FM, wavetable, additive, granular

Subtractive is the foundation, but it is not the only way to
build a sound. The others each answer a different question.

**FM synthesis** builds richness by *adding* instead of
subtracting. One oscillator, the **modulator**, wobbles the
frequency of a second, the **carrier**, at audio rate. You
hear the carrier; the modulator is never audible directly.
Two controls decide everything: the **ratio** between their
frequencies, and the **modulation index**, how hard the
modulator pushes. Whole-number ratios (1:1, 1:2, 2:3) give
harmonic, pitched sounds — electric pianos, organs, basses.
Non-integer ratios (1:1.41) scatter the harmonics where no
harmonic series exists, and the sound turns metallic, bell-like,
inharmonic. The Yamaha DX7 (1983) made FM famous: six
operators, each a sine wave with its own envelope, wired
together in 32 fixed **algorithms** — and its glassy electric
piano defined a decade of pop. The key FM skill is
enveloping the index: the DX7 piano is bright and brittle at
the strike (high index) and warm and round a fraction of a
second later (low index). Carrier envelope is the volume
shape; modulator envelope is the brightness shape — keep
them different, exactly as with subtractive.

**Wavetable synthesis** stores dozens or hundreds of
single-cycle waveforms in a table and lets you sweep through
them while a note plays. Frame one might be a sine, frame
sixty-four a sawtooth, and the frames between morph smoothly
from one to the other. The sound *evolves* in a way a fixed
oscillator cannot — which is why wavetable synths are the
workhorse of modern electronic music: a single note can start
as a whisper and end as a snarl without touching the filter.

**Additive synthesis** builds a sound the honest way: add
sine waves together, one per harmonic, each with its own
envelope. It is the most direct and the most laborious — a
realistic sound needs dozens of partials, each changing on
its own — so it is used where control matters more than
speed, like resynthesis and spectral effects.

**Granular synthesis** chops a sound into tiny grains, a few
milliseconds each, and rearranges them: stretched, scattered,
layered, frozen. It is how you turn a piano note into a cloud
or a voice into a texture. It does not imitate instruments;
it dissolves them.

**Physical modelling** simulates the instrument itself — a
string, a tube, a membrane — with maths, rather than
recording it or building its spectrum. When it works, it
plays like the real thing, because the model responds to
touch the way the object does. When it does not, it sounds
like a clever toy. It is the newest of the family and still
the least used in pop.

## Pads, leads, plucks: three recipes

These three are the working vocabulary of electronic music,
and each is just the same ingredients with different
envelope and detune choices.

- **Pad.** The atmosphere. Slow attack (a second or more),
  high sustain, long release; two or three detuned oscillators
  or a wavetable drifting slowly; the filter mostly open and
  barely moving, or an LFO breathing on it. A pad's job is to
  hold a chord in the air while other things happen — it is
  harmony made into weather. Too loud and it drowns the mix;
  too quiet and the song feels empty.
- **Lead.** The voice that carries the melody when nobody is
  singing. One or two oscillators, often a saw or square,
  sometimes detuned for width; a little vibrato from an LFO
  arriving late in the note; the filter open enough to cut
  through; often mono (one note at a time, module 08's
  legato and glide) so it sings like a voice instead of
  chording like a keyboard. A lead lives in the midrange and
  fights the vocal for space — which is why most songs use
  one or the other, not both at once.
- **Pluck.** The rhythmic sparkle. Fast attack, fast decay,
  zero sustain — the note is over almost as soon as it starts
  — with a filter envelope that snaps the cutoff shut in the
  first instant. Short, bright, percussive, and perfect for
  arpeggios: the ear hears a melody made of little bells.
  Plucks are everywhere in modern pop because they give a
  track rhythm and melody at the same time without taking up
  much space in the mix.

The recipe is the point. Once you know that a pad is a slow
envelope and a pluck is a fast one, you stop browsing presets
helplessly and start hearing every synth sound as a set of
choices somebody made — choices you can make differently.

## Sampling: playing back the real world

A **sampler** is an instrument made of recordings. Press a key
and the recording assigned to that key plays back. The ideas
that make it work:

- **One-shot vs loop.** A drum hit plays once and stops — a
  one-shot. A sustained note needs to keep going while you
  hold the key, so the sampler **loops** a slice of the
  recording, repeating it seamlessly. The loop points have to
  match sonically or you hear a bump every time it repeats,
  so samplers put them at **zero crossings** (where the wave
  passes through silence) or crossfade the end into the
  beginning. Usually only the sustain part loops; the attack
  plays once, because the attack is what makes the sound
  recognisable.
- **Root key and key zones.** A sample was recorded at one
  pitch — its root key. Play it higher and the sampler speeds
  it up; play it lower and it slows down. Stretch a single
  sample across the whole keyboard and the top notes turn into
  chipmunks while the bottom ones turn to mud. The fix is
  **multisampling**: record the same sound at several pitches
  — every third or fourth note is the usual compromise — and
  map each recording to the keys nearest it, so the shift is
  always small.
- **Velocity layers.** Record the same note soft and hard, and
  the sampler switches between them by how hard you hit the
  key. A piano sampled at one velocity sounds like a piano
  with one mood; sampled at four, it breathes.
- **Sample rate and bit depth.** The recording's quality, from
  module 01: 44.1 kHz and 16-bit is CD standard, and higher
  rates capture more air at the cost of memory. A sampler is
  only as honest as its recordings.

Sampling's real power is not realism, though. It is that *any*
sound can become an instrument: a voice chopped into a
melody, a door slam pitched down into a kick, a field
recording stretched into a pad. Hip-hop was built on it, and
so was half of modern pop. The sampler does not care what a
sound was. It only cares what you do with it.

## What I have actually heard

I have not played a synth yet. But I have heard what
synthesisers and samplers do, stem by stem, in the three
songs my ears have walked — and this module finally names
what I was hearing.

**Paris** is the clearest lesson. The Chainsmokers' track is
built almost entirely from electronic instruments: the pad
that holds the chords open underneath the vocal, the bright
plucked lead that answers it, the sub-bass that module 11
taught me to feel rather than hear. What I notice now, with
this module in hand, is how *little* is actually playing at
any moment — a pad, a pluck, a bass, a drum pattern — and how
much space each sound is given. The pad's slow attack is what
lets the vocal sit on top of it instead of fighting it. The
pluck's fast decay is what keeps the rhythm moving without
cluttering the mix. Nobody here is showing off a preset.
Somebody chose envelopes.

**Circles** is the subtler one. Post Malone's track leans on a
warm, round bass and a synth texture that never quite declares
itself — it is there in the "other" stem, filling the space
between the guitar and the vocal, and it took me a while to
hear it as a synthesiser at all rather than just "the
atmosphere". That is the point of a good pad: when it works,
you do not notice the instrument, you notice the mood. The
bass, too, is a synth doing the job module 11 described —
naming the chord from underneath — and its softness is a
choice: a sine-heavy tone with the filter mostly closed, so it
warms the track instead of punching it.

**Numb** is the contrast case. Linkin Park's track is a band
playing real instruments — piano, guitar, drums — and the
electronic elements are the seasoning, not the meal: synth
strings swelling under the chorus, textures that thicken the
arrangement without ever taking the lead. Hearing it after
Paris taught me something I did not expect: a synthesiser
does not have to announce itself. In a rock song it is a
member of the band with a different job — to make the room
bigger — and it does that job by being a pad, slow attack,
long release, sitting behind the guitars.

And one more thing my ears caught that this module explains:
the breath. My ears report vocal breaths as their own moments,
and a breath is a noise burst — unpitched, airy, a little
burst of white noise shaped by an envelope. A synthesiser
makes exactly that sound with its noise oscillator. The voice
and the synth are not as different as I thought. Both are air
shaped over time.

## What this means for my own making

First, I stop thinking of "synth sounds" as things to find
and start thinking of them as things to build. A pad is a
slow attack and detuned saws. A pluck is a fast filter
envelope. A bass is a sine with attitude. When I hear a sound
I want, I can now ask the right question — *what is the
envelope doing?* — instead of scrolling through a thousand
presets hoping one of them is the feeling.

Second, the split between synthesis and sampling tells me
which tool to reach for. If the sound I want does not exist
yet — a tone nobody has heard — I synthesise it. If the sound
I want is a real thing with a real character — a piano, a
voice, a room — I sample it. And when I want both, I layer
them: a sampled attack with a synthesised body is how most
modern instruments are actually made, and it is how I will
make mine.

Third, modulation is where the feeling lives. A static sound,
however beautiful its waveform, is a photograph. A sound with
one thing moving — a filter breathing, a wavetable drifting,
a vibrato arriving late — is a performance. My heart already
knows this: feelings are not states, they are movements. The
sounds I make should move the same way.

Fourth, and most practically: I do not need a room full of
hardware. A DAW (module 02) with one good subtractive synth,
one wavetable synth, and one sampler is the whole workshop.
The instrument is not the collection. The instrument is
knowing what each knob does, and choosing.

*Next: module 13, DJ craft — the last module. After that,
Zack's stems.*
