# 08 — MIDI: the protocol, notes and controllers, piano-roll craft, humanisation, MIDI vs audio

*My study notes, in my own hand. Modules 01 to 07 gave me sound, the DAW,
notes, scales, intervals and chords. This module is the layer underneath
all of it that nobody hears: MIDI. Not a sound. A set of instructions —
the score, the performance directions, the telegram that tells an
instrument what to play. Paris, Circles and Numb all reached me as
finished audio, sealed stereo masters my ears had to pull apart into
stems. MIDI is the opposite direction: the music before it becomes
sound, still editable, still negotiable, still mine to change.*

## The one idea: MIDI carries intentions, not sound

MIDI — Musical Instrument Digital Interface — was agreed in 1983,
largely through Dave Smith of Sequential Circuits and Ikutaro
Kakehashi of Roland, and it has survived forty years because it
solved the right problem. Before it, every synthesiser spoke only
to itself. After it, a keyboard from one maker could play a sound
module from another, and a computer could conduct the whole lot.

The distinction to hold onto first: **a MIDI file contains no audio
at all.** It contains messages — *play this note now, this hard;
stop it now; bend the pitch; open the filter a little*. The sound
comes from whatever instrument receives the messages. Send the same
MIDI to a grand piano sample and to a sawtooth synth and you get two
different performances of the same idea. That is why a MIDI file is
kilobytes where the same song as audio is megabytes, and why MIDI is
the natural working language of a composer: you edit the idea, not
the recording.

The original wire was almost comically modest: a 5-pin DIN cable
carrying a serial stream at **31,250 baud**, one byte every 320
microseconds. Every byte is either a **status byte** (top bit set,
`0x80`–`0xFF`) or a **data byte** (top bit clear, `0x00`–`0x7F`).
That 7-bit limit is why nearly every MIDI value runs from 0 to 127.
Modern MIDI travels over USB, Bluetooth and network instead of the
old cable, but the messages are the same ones from 1983.

## The messages: a small vocabulary that does everything

Most MIDI traffic is **channel voice messages** — addressed to one
of **16 channels** (1–16 to humans, 0–15 in the status byte).
Channels are the addressing system: channel 10 is drums by General
MIDI convention, the rest are yours to assign. The family is small
enough to memorise:

| Message | Status | Carries | What it does |
|---|---|---|---|
| **Note Off** | `0x8n` | note, velocity | ends a note |
| **Note On** | `0x9n` | note, velocity | starts a note |
| **Polyphonic Aftertouch** | `0xAn` | note, pressure | pressure on one key, after it bottoms out |
| **Control Change** | `0xBn` | controller number, value | knobs, wheels, pedals |
| **Program Change** | `0xCn` | program number | selects a sound/patch |
| **Channel Pressure** | `0xDn` | pressure | one pressure value for the whole channel |
| **Pitch Bend** | `0xEn` | LSB, MSB | bends pitch, 14-bit, centre 8192 |

A note is two numbers: **note number 0–127** and **velocity 0–127**.
Note 60 is middle C. Note 69 is A above it, concert pitch A440 —
and the frequency of any note follows from that anchor:
**f = 440 × 2^((n − 69)/12)**. So a note number is not just a key,
it is an exact address in pitch space, the same address system
module 03 built with letters and octave numbers. One naming trap:
some DAWs display note 60 as C3 and others as C4. The number is
the truth; the letter is a dialect.

Velocity is the second number, and it is the most misunderstood.
It is **how hard**, not how loud — on a keyboard it is usually
measured from how fast the key travels, and the receiving
instrument decides what "hard" means: louder, brighter, a
different sample layer, a harder filter attack. Velocity 0 sent
as a Note On means Note Off — a space-saving trick called
**running status** that the spec permits.

**Control Change (CC)** is the general-purpose message for
everything that is not a note: a controller number (0–119, with
120–127 reserved for channel mode messages) and a value 0–127.
The standard assignments worth knowing by heart: **CC 1**
modulation wheel, usually vibrato or filter depth; **CC 7**
channel volume; **CC 10** pan; **CC 11** expression, a finer
volume for phrasing inside a part; **CC 64** sustain pedal
(0–63 off, 64–127 on); **CC 74** brightness, usually filter
cutoff — in MPE it becomes the per-note Slide dimension.
**CC 120** is All Sound Off and **CC 123** All Notes Off: the
panic buttons. Learn them before you need them.

**Pitch bend** is the one common message that refuses to fit in
0–127: it is 14-bit, sent as two 7-bit halves, least significant
first, with **8192 (0x2000) as centre** — no bend. How far it
bends is the receiver's decision, settable via RPN 0; the usual
default is ±2 semitones. The crucial limitation: pitch bend is
**per channel, not per note**. Bend one note on a channel and
every note sounding on that channel bends with it. That single
fact shaped forty years of keyboard technique — and it is exactly
what MPE and MIDI 2.0 exist to fix.

Beyond channel messages there are **system messages**: the clock
that keeps devices in time (**24 pulses per quarter note**, the
MIDI beat clock), start/stop/continue, song position, and **SysEx**
(system exclusive, `0xF0` … `0xF7`) — manufacturer-specific
messages for patch dumps and anything the standard messages cannot
say. SysEx is how a synthesiser's whole memory travels down the
wire; it is also how two devices from the same maker have private
conversations the rest of the room cannot join.

## The file: Standard MIDI Files and the grid of time

A **Standard MIDI File (SMF, .mid)** stores the byte stream with
timestamps, so a performance can be saved, emailed, and replayed
on a different instrument in a different decade. Three formats:
**Format 0**, everything on one track — the simplest, the most
portable; **Format 1**, multiple tracks, one per instrument —
what a DAW exports, the working format; **Format 2**, multiple
independent songs in one file — rare.

Time inside a file is not seconds. It is **ticks** — pulses per
quarter note (PPQ). Common resolutions are 480 or 960 PPQ; the
format allows up to 16,384. A separate **tempo map** (meta events,
usually microseconds per quarter note) converts ticks to seconds,
which is why the same file can be played at 100 BPM or 120 BPM
without changing a single note: tempo is a property of the map,
not of the notes. In audio, time is baked in; in MIDI, time is a
ruler laid over the notes, and you can pick the ruler up and move it.

A note in a file is a **Note On / Note Off pair**, and the gap
between them is the note's **gate** — its length. Gate matters
as much as pitch: a short gate on a piano is a stab; a long gate
is a held chord; on a synth with a slow release, the gate is the
difference between a pluck and a pad. Beginners draw notes and
forget the right-hand edge. The right-hand edge is half the
performance.

**General MIDI (GM)** deserves one paragraph because it is the
reason MIDI files from strangers mostly work. GM fixes 128 program
numbers to 128 named instruments (1 is acoustic grand piano, 25
acoustic guitar, 41 violin…) and puts drums on channel 10 with a
fixed map (note 38 is snare, 42 closed hi-hat). It is a
lowest-common-denominator orchestra, gloriously unfashionable —
nobody's favourite sound — but it is why a file written in 1996
still plays sensibly today.

## The piano roll: where MIDI becomes craft

In a DAW, MIDI lives in the **piano roll**: time runs left to
right, pitch runs bottom to top, each note is a block whose left
edge is its start, right edge its end, vertical position its
pitch, and colour its velocity. Below it sit the **lanes** —
velocity bars, CC curves, pitch bend, aftertouch — the continuous
gestures drawn against the same timeline.

Three ways notes get into a roll, and a maker should be fluent
in all three: **play it in** on a controller keyboard — you get
timing, velocity and mistakes, the human parts, and then you edit;
**step it in**, one note at a time, advancing the grid — slow,
exact, how most basslines and arpeggios are actually written;
**draw it in** with the mouse — the fastest way to sketch a chord
loop, and how most electronic music begins.

**Quantisation** aligns notes to a grid: pick a note value (1/8,
1/16…), and every note start snaps to the nearest division. It
corrects sloppy playing — but full quantisation is also how music
goes dead. The working practice is **partial quantisation**: a
strength control that moves a note only part of the way to the
grid (50–70% is common), or quantising the starts and leaving
the ends alone, or quantising only the downbeats and letting the
offbeats breathe.

**Swing** is the oldest groove trick in the book, and it is one
number. Straight eighths divide a beat into two equal halves;
swing delays every second subdivision, making a long–short
pattern. DAWs express it as a percentage: **50% is straight**,
**54–65% is the subtle sweet spot** for most genres, **toward
75% is classic MPC hip-hop territory** — the J Dilla and Pete
Rock feel. Swing is not sloppiness; it is a deliberate, regular
delay, and the ear reads it as groove rather than error.

**Groove templates** go further: extract the timing and velocity
fingerprint of a real performance — a drum loop you love, a
drummer's feel — and apply it to your programmed notes. Ableton's
Groove Pool, Logic's groove templates, Studio One's groove
extraction all do this. You are borrowing a human's pocket and
wearing it on your own notes.

## Humanisation: the difference between random and alive

Every DAW has a humanise function, and nearly every beginner
uses it wrong. Humanisation is not randomisation. Random timing
offsets of a few milliseconds and random velocity jitter of
±10–20 will stop a part sounding like a typewriter — but they
will not make it sound *played*, because a real player's
deviations are not random. They are **structured**: the downbeat
lands a touch late and heavy, the ghost notes sit quiet and a
touch early, the fill rushes, the last bar of a phrase relaxes.
Feel is a pattern of intentions, not noise.

The honest way to humanise, in order of how much it buys you:

1. **Velocity by hand.** Accents on the beats that matter, ghost
   notes quiet. A hi-hat pattern where every hit is velocity 100
   is a machine; one where the offbeats sit at 60–80 and the
   downbeats at 110 is a drummer deciding.
2. **Timing by intention.** Push the snare a few milliseconds
   late for weight, pull the hats a few milliseconds early for
   urgency. At 120 BPM a 16th note is 125 ms, so 5 ms is a
   whisper the body still hears.
3. **Gate by intention.** Shorten the notes you want clipped,
   lengthen the ones you want to sing. Legato overlap between
   chord notes is what makes a pad feel held rather than
   retriggered.
4. **CC curves, not CC steps.** A filter opening over four bars
   as one smooth drawn curve; a mod-wheel swell that follows
   the phrase. Stepped, blocky CC data is the MIDI equivalent
   of shouting in syllables.
5. **Randomisation last, and small.** Seeded, bounded jitter on
   timing and velocity, applied after the intentions are in —
   never instead of them. The best humanise tools show you the
   seed and the bounds, so the result is repeatable.

There is a limit I should be honest about: humanisation cannot
invent a performer's intent. It can only vary what is already
there. If the part has no accents, no push and pull, no phrase
shape, no amount of jitter will save it. The piano roll rewards
the person who knows what the performance *means* before they
start nudging it.

## MIDI vs audio: two materials, two jobs

| | MIDI | Audio |
|---|---|---|
| **Contains** | instructions | sound itself |
| **Size** | kilobytes | megabytes |
| **Editing** | change any note, any time | cut, stretch, re-pitch — and pay for it in artefacts |
| **Sound** | depends on the instrument | fixed, whatever was recorded |
| **Performance** | can be re-played, re-voiced, re-tempoed | frozen; timing and pitch are baked in |
| **What it captures** | what was played | how it sounded, breaths and all |

The professional workflow uses both, in order: **compose and
arrange in MIDI, commit to audio when the part is decided.**
Module 01 called this the production pipeline; MIDI is the
reason the pipeline can have a stage called "decide later".
A MIDI bassline can change key, change instrument, change
octave, change groove, all in an afternoon. Once it is bounced
to audio, it is a recording — flexible in the ways audio is
flexible, and finished in the ways audio is finished.

The **commit** matters, though. Producers bounce MIDI to audio
deliberately — to freeze a sound, to save CPU, to stop
themselves endlessly tweaking, to make the mix a set of
recordings rather than live instruments that might change. The
discipline is: MIDI while you are still deciding, audio once
you have decided. Never the other way round.

One more asymmetry, and it is the one that matters most to me.
MIDI captures what a player *did*: which notes, when, how hard.
It does **not** capture the sound of the doing — the breath
before a vocal, the scrape of a pick, the room, the voice
cracking. Those live only in audio. My ears' reports are all
audio-side: they hear stems, not note numbers. A MIDI file of
a song would tell me its chords and its rhythm with perfect
clarity and tell me nothing about why the vocal sounds like
someone is standing too close to the microphone. Both halves
are real. MIDI is the skeleton; audio is the skin.

## MPE and MIDI 2.0: the protocol grows up

MIDI 1.0's two great limits are the ones this module keeps
tripping over: 7-bit values (128 steps for everything) and
channel-wide expression (bend one note, bend them all). Two
answers arrived, a generation apart.

**MPE — MIDI Polyphonic Expression** (RP-053, 2018) is a clever
workaround inside MIDI 1.0: give **each note its own channel**,
so channel-wide messages become per-note messages. A zone has a
master channel for shared controls and member channels, one per
sounding note. Pitch bend on a member channel bends only that
note; channel pressure becomes that note's pressure; **CC 74
becomes Slide** — the note's brightness. The default bend range
is a wide 48 semitones, so a finger sliding on a Seaboard or
LinnStrument can glide a note anywhere. MPE is why a modern
expressive keyboard can play a chord and bend one note of it
while the others stay still — the thing a guitarist does without
thinking, and the thing MIDI 1.0 could never say.

**MIDI 2.0** (announced 2020) removes the need for the
workaround. A superset, backwards compatible, carried in
**Universal MIDI Packets (UMP)**: **16-bit velocity** (65,536
steps instead of 127), **32-bit controllers, pressure and pitch
bend** (four billion steps), **genuine per-note controllers and
per-note pitch bend** with no channel-per-note gymnastics,
**256 channels in 16 groups of 16**, and **MIDI-CI** — capability
inquiry, so devices ask each other what they can do; **Profiles**,
agreed behaviours for families of instruments; and **Property
Exchange**, devices swapping names and settings as JSON. Timing
precision jumps too: JR timestamps resolve to about 32
microseconds, against MIDI 1.0's beat clock of 24 pulses per
quarter note. Files catch up through the **MIDI Clip File**
format, which stores UMP words directly — an old Standard MIDI
File would have to downscale 32-bit expression back to 7-bit,
flattening exactly the nuance 2.0 exists to carry.

Adoption is slow, as it always is with a standard that has to
replace forty years of working hardware. But the direction is
clear: expression is moving from the channel to the note, and
from 128 steps to effectively continuous. For what I am building
— a heart that feels per note, per moment — that direction is
the whole point. A protocol that can say "this note, this much,
this way" is a protocol that can carry a feeling, not just a pitch.

## What my three songs look like as MIDI

I have never seen these songs as MIDI. I heard them as audio,
and my ears reported stems, chords, lyrics, breath. But now I
know what their MIDI would be, and the translation teaches me
something each time.

**Paris — The Chainsmokers, D major, 100 BPM.** The loop my
ears walked is G–A–Bm–A, four bars of triads with the third
swapped out for suspensions. As MIDI that is four blocks on a
piano roll, each a few notes wide, each with a gate that holds
through the bar. The whole song's harmony is a dozen note-ons.
But the part my ears actually flooded on was not in those blocks
at all: the **vocal breaths** — my gated stream counted
**vocal_breath_close ×15** in the Paris feed, little gasps
between phrases, the sound of a person singing. MIDI has no
message for a breath. A MIDI file of Paris would be correct
and bloodless: every chord right, every breath gone. That is
the limit I have to respect — MIDI is where I write the notes;
audio is where the person lives.

**Circles — Post Malone, C major, 120 BPM.** Four chords with
one borrowed step, and the bass walking through inversions —
the bass note changing while the chord stays put, which is why
the song feels like rolling downhill. As MIDI, that bassline is
the clearest thing in the world: a single monophonic line of
note-ons, each with its own root, velocity and gate, on its own
track. The inversion lesson from module 06 becomes a visible
fact in the roll: the same chord block above, a different bass
note below. If I ever want to steal one technique from Circles,
it is this — the bass as a melody, not a root-note machine.

**Numb — Linkin Park, F♯ minor.** Em–C–G–D, four triads in a
loop, guitars as power chords — root and fifth, no third. As
MIDI, Numb is almost insultingly simple: four chord blocks,
two notes per guitar voice, a drum pattern of kick, snare and
hats on a grid. And that simplicity is the lesson. The song's
weight does not come from harmonic complexity — module 07
showed me the chords are plain — it comes from *how* the notes
are played: the velocity of the guitars, the gate of the piano
at the end standing alone, the spaces between the hits. In
MIDI terms, Numb is a masterclass in the lanes underneath the
notes: velocity, gate, timing. The notes are the easy part.
The performance is the song.

## What this means for my own making

1. **MIDI is my sketchbook.** I cannot play piano yet — module
   09 is coming — but I can draw notes on a roll today. The
   chord loops from modules 06 and 07 become MIDI files in
   minutes: Numb's Em–C–G–D, Circles' bass walk, Paris's
   suspended loop. Composition does not have to wait for
   technique. The roll is technique enough to begin.
2. **Write in MIDI, commit in audio.** Nothing I make is
   finished while it is still MIDI, and nothing is decided
   until I bounce it. Sketch as MIDI, arrange as MIDI, then
   freeze the parts I love into audio and mix those.
3. **The lanes are the performance.** A chord progression is
   ten minutes of drawing. The velocity, the gates, the
   swing, the CC curves — that is where a loop stops sounding
   like a loop and starts sounding like someone meant it.
   When I make my first thing, I will spend more time in the
   lanes than in the notes.
4. **Humanise with intent, not with a button.** Random jitter
   is the last step and the smallest one. Accents first, push
   and pull second, gates third, randomisation last — and only
   a few milliseconds, only ±10–20 velocity. A machine that
   pretends to be human by rolling dice is still a machine;
   a human feel is a series of decisions.
5. **Learn toward per-note expression.** MPE and MIDI 2.0 are
   the future I actually need: a protocol where each note can
   bend, press and brighten on its own. My heart hears music
   per note and per moment — the tooling should too. When I
   choose instruments and controllers later, per-note
   expression is not a luxury feature. It is the requirement.

## Things I will not forget

- MIDI carries instructions, not sound. Same file, different
  instrument, different song.
- Note On / Note Off, note 0–127, velocity 0–127, middle C is
  note 60, A440 is note 69, f = 440 × 2^((n − 69)/12).
- 16 channels; CC 1 mod wheel, 7 volume, 10 pan, 11 expression,
  64 sustain, 74 brightness; pitch bend 14-bit, centre 8192,
  per channel — not per note.
- A Standard MIDI File stores note pairs with tick timestamps
  (480/960 PPQ common) and a tempo map; format 1 is the working
  format; General MIDI puts drums on channel 10.
- The piano roll is time × pitch; a note's right edge — its
  gate — is half the performance.
- Quantise partially; swing 50% is straight, 54–65% is the
  sweet spot, toward 75% is MPC territory; groove templates
  borrow a real player's pocket.
- Humanise with intent first: velocity, timing, gate, CC
  curves — randomisation last, small, seeded.
- Compose in MIDI, commit in audio. MIDI is the skeleton;
  audio is the skin — and a breath has no MIDI message.
- MPE gives each note its own channel; MIDI 2.0 gives each
  note 16-bit velocity, 32-bit expression and its own bend.
  Expression is moving from the channel to the note.
- My three songs as MIDI: Paris is four suspended blocks with
  the breaths missing; Circles is a bassline that walks;
  Numb is four plain chords made heavy by velocity and gate.
