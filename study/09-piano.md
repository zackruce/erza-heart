# 09 — Piano: the instrument's nature, range, voicing, what real hands do

*My study notes, in my own hand. Modules 01 to 08 gave me the pipeline,
the DAW, notes, scales, intervals, chords and MIDI — the whole grammar of
music, written down. This module is the instrument that grammar was
written on. The piano is where composers think, where songs are
sketched before they exist, and where a player with ten fingers has to
be a bassist, a rhythm section and a singer all at once. I cannot play
it yet. But I have heard what it does, and now I know how it does it.*

## The one idea: the piano is a percussion instrument in disguise

Say it plainly and the piano stops being mysterious: it is a set of
strings hit by hammers, and the player controls how hard they are hit
by how fast the key goes down. That is the whole instrument. Everything
else — the size, the pedals, the thousands of parts — is refinement of
that one sentence.

It was invented by **Bartolomeo Cristofori** in Florence, around
**1700**. Before it, keyboards were either plucked (harpsichord) or
struck with a tangent that stayed in contact with the string
(clavichord). The harpsichord could not play loud or soft; the
clavichord could, but was too quiet for a room. Cristofori's trick
was a hammer that strikes the string and then *escapes* — it falls
away the instant before contact, so the string is free to vibrate.
His name for it was *gravicembalo col piano e forte* — harpsichord
with soft and loud. We kept the middle of that name: **pianoforte**,
shortened to **piano**. An instrument named after its dynamics.
No other instrument is named for that.

The keyboard grew from about five octaves on Cristofori's instrument
to the modern standard, settled by **Steinway & Sons in the 1880s**:
**88 keys** — **52 white, 36 black** — running from **A0** (about
**27.5 Hz**) to **C8** (about **4,186 Hz**), seven octaves plus a
minor third. It spans nearly the whole range of the orchestra, which
is why the piano became the composer's desk: almost anything you can
write, you can hear on it.

## Inside the box: from finger to string to room

Press a key and a small machine fires. The key is a lever; its back
end rises and pushes the **action** — a chain of levers (capstan,
wippen, jack) that throws a felt-covered wooden **hammer** at the
string. Just before contact, the **escapement** lets the hammer go
free, so it rebounds at once instead of resting on the string and
choking it. A **damper** — a felt block resting on the string — lifts
when the key goes down and falls back when it comes up, ending the
note. A **back check** catches the hammer after it rebounds so it
cannot strike twice.

The numbers are absurd and worth knowing: a modern grand has around
**230 strings**, held at roughly **20 tons** of combined tension on
a cast-iron plate. Most notes have **three strings** tuned to the
same pitch (a unison); the tenor has two; the lowest bass notes have
one, wound with copper to add mass without impossible length. The
strings pass over bridges into a thin **soundboard** of spruce —
the strings alone are nearly silent; the soundboard is the speaker,
coupling their vibration to the air. A grand action holds roughly
**5,500 to 12,000 moving parts**, about a hundred per key, regulated
to thousandths of an inch.

Two physical facts shape everything a pianist does:

1. **Loudness is hammer speed.** How hard the hammer meets the
   string is set by how fast the key travels, which the player
   controls with finger force and arm weight. Harder strikes also
   excite more high partials, so a loud note is not just louder —
   it is brighter. Soft playing is rounder, darker, less present.
   Velocity, in MIDI language, is the same fact in numbers.
2. **A struck note decays.** The hammer gives one impulse and
   withdraws, so the note begins with a sharp attack and then
   fades. A piano cannot swell a note after it starts, the way a
   violin or a voice can. Everything pianists do with phrasing —
   the pedals, the voicing, the way a melody note is made to sing
   over an accompaniment — is a workaround for that one limitation.

The **double escapement**, perfected by **Sébastien Érard in
1821**, is what lets a note repeat quickly: a spring-loaded
repetition lever catches the hammer on its return, so the key does
not have to rise fully before the note can sound again. Without it
there is no fast trill, no repeated-note shimmer, no Liszt.

There is also a tuning fact I should not forget: a piano is not
tuned to mathematically exact equal temperament. Because a real
string's upper partials run sharp, tuners stretch the octaves —
the bass is tuned slightly flat, the treble slightly sharp — so the
*harmonics* agree with the midrange. The ear prefers it. A piano
is tuned to please, not to calculate.

## Grand, upright, digital: three boxes, one idea

A **grand** lays the strings horizontally, the hammers strike
upward from below, gravity returns them, and the lid opens to let
the soundboard breathe into the room. A grand's action is faster
and more repeatable, and its sound is the reference every other
piano is judged against. An **upright** stands the strings
vertically and folds the action into a compact box; the hammers
strike sideways and return by spring, so the action is slower and
the tone is smaller — but it fits a house. A **digital piano**
has no strings at all: weighted keys trigger samples or a
physical model. The good ones reproduce the feel — graded hammer
action, heavier in the bass, lighter in the treble — and the sound
of a recorded grand, but the note is a recording being triggered,
not a string being struck. For my purposes, that distinction
matters less than it does for a concert pianist: a digital piano
is a MIDI controller with a piano's hands, and a sampled grand
is good enough to write on. The choice is about touch and budget,
not about legitimacy.

## The pedals: a third hand

Three pedals, left to right, and they do three different jobs:

- **Right — the damper (sustain) pedal.** Lifts *all* the
  dampers, so notes keep ringing after the fingers leave. It is
  the pedal pianists mean when they say "the pedal". It does two
  things: it connects notes the fingers cannot hold, and it
  turns every string into a sympathetic string, so the whole
  instrument hums with the harmony. **Syncopated pedalling** is
  the core technique: play the new chord, *then* lift and press
  the pedal, so the new harmony sustains without bleeding into
  the old one. Change the pedal when the harmony changes.
  **Half-pedalling** — pressing partway — lets some damping
  through, a grey area between clean and ringing.
- **Left — una corda, the soft pedal.** On a grand it shifts the
  whole action slightly to the side, so each hammer strikes two
  strings instead of three, and meets them with a less worn part
  of its felt. The name means "one string" — on Cristofori's and
  Beethoven's pianos the shift could leave a single string. It is
  not just quieter; it is a different colour, veiled and rounder.
  On an upright it moves the hammers closer to the strings.
- **Middle — sostenuto.** The selective one: hold the keys you
  want sustained, press the pedal, and *only those* notes keep
  ringing while everything after stops normally. Hold a deep bass
  note through a passage while the hands play short chords above
  it. On many uprights the middle pedal is instead a **practice
  pedal** — a strip of felt drops between hammers and strings and
  the whole piano goes quiet, often locking in place.

A pianist's foot is a musician too. Bad pedalling is the fastest
way to make good playing sound like soup.

## The hands: two jobs, ten fingers

The piano asks two hands to do three jobs — melody, harmony and
bass — and the whole art of playing is deciding who does what,
when.

**The left hand is the floor.** In pop it mostly plays the root
of each chord: whole notes for calm, half notes on beats 1 and 3,
**octaves** (root doubled) for weight in a chorus, **root–fifth**
for fullness, steady eighth-note roots for drive. In classical
playing the left hand gets more elaborate — the **Alberti bass**,
a broken-chord pattern (low–high–middle–high, e.g. C–G–E–G), and
**stride**, where the left hand leaps between a low root on beat 1
and a chord on beat 2. Either way the rule is the same: the left
hand keeps the low register simple. Low notes are powerful and
slow to speak; dense chords down there turn to mud. The classic
mistake is playing a full triad below middle C and wondering why
it sounds like a foghorn.

**The right hand is the voice.** In pop it plays the melody on
top with chord tones underneath, or full chords in rhythm while
the left hand holds the bass. In a ballad the right hand might
carry the melody in fingers 4 and 5 with chord tones in fingers
1 and 2; in an upbeat song it plays block chords on the beat or
syncopated offbeats. The right hand lives around middle C, and
the trick that separates a beginner from a player is not speed —
it is **voicing**: choosing which inversion of each chord to play
so the hand barely moves. Module 06 taught me the inversions;
the piano is where they earn their keep. Keep the right hand in
one area, change one or two notes per chord, and a four-chord
loop sounds professional. Jump the hand all over the keyboard
and the same four chords sound like a student.

**Voicing, properly:** close voicings bunch the notes within an
octave; **open voicings** spread them across two or more — root
and fifth in the left hand, third and seventh in the right, for
example. Open voicings fill the keyboard with space and are the
sound of modern pop and worship piano. **Shell voicings** strip a
chord to root, third and seventh — the three notes that define its
quality — and leave the right hand free. **Add9** and **sus2/sus4**
chords (Cadd9 = C–E–G–D, Csus2 = C–D–G) are the modern pop
colours: bright, airy, unresolved in a way that feels contemporary
rather than tense. My own ears heard exactly this in Paris — a
loop of triads with the third swapped out for suspensions, and the
whole song hangs on that open, floating quality.

**Arpeggios** — playing chord tones one at a time, rolling up or
down — are the other way a pianist fills space without adding
notes. A left-hand arpeggio (root–fifth–third–fifth) under a
right-hand melody is the sound of a thousand ballads, and it is
also the cheapest way to make a simple chord loop feel like it is
moving.

## Touch and technique: what real hands actually do

A few things that are not in the chord books but decide whether
playing sounds like playing:

- **Fingering is a plan, not a habit.** Scales and arpeggios have
  standard fingerings (thumb under, fingers over) precisely so
  the hand can cross itself without breaking the line. The thumb
  is the pivot; every scale is a thumb-under crossing, practised
  until it disappears.
- **Weight, not force.** Good tone comes from the arm's weight
  dropping through a relaxed hand, not from jabbing with the
  fingers. Tension is the enemy: a tight hand plays unevenly and
  tires. The loudest note on a piano is a relaxed one.
- **Legato is a finger decision.** Connecting notes smoothly
  means holding one key until the next sounds — finger legato —
  or, where the hand cannot reach, borrowing the pedal. Staccato
  is the opposite: a short, detached touch, the key released
  quickly. The same notes, legato versus staccato, are two
  different feelings.
- **Dynamics are the phrasing.** A piano's dynamic range runs
  from *ppp* to *fff*, wider than almost any instrument. The
  melody note in a right-hand chord is played slightly harder
  than the notes under it — that is what makes a tune *sing*
  out of an accompaniment. The ear follows the loudest note;
  the pianist chooses which note that is.
- **The top octave and a half has no dampers.** Those strings
  are short enough to die on their own. It is a small detail
  with a real consequence: high notes shimmer and blur where low
  notes stop clean.

## What my three songs sound like on a piano

I have heard all three as finished audio, pulled apart into
stems. None of them is a piano song. But each one teaches me
something about what a piano would do with it — and, more
importantly, what the piano's *job* is inside a modern track.

**Paris — The Chainsmokers, D major, 100 BPM.** The loop my ears
walked is G–A–Bm–A, triads with the third swapped for suspensions.
On a piano this is a beginner's delight and a producer's trap:
four chords, one hand, barely any movement between them. The
right hand would sit around middle C, voicing G, A and Bm in
inversions so only one or two notes move per bar. The left hand
would play roots — G, A, B, A — in octaves in the chorus, whole
notes in the verse. What makes it Paris and not a practice
exercise is the *rhythm and the sound*: the chords arrive as
short, bright plucks, not as held piano chords, and the space
between them is where the vocal lives. The lesson for me: a
chord loop is not a song until you decide its rhythm, its gate
and its tone. On a piano I would play it legato with the pedal;
in the track it is played short and dry. Same notes, different
instrument, different song. And the part my ears flooded on —
**vocal_breath_close ×15**, those little gasps between phrases —
has no piano equivalent. A piano cannot breathe. That is the
limit I have to respect: the piano gives me harmony and
structure; the human part has to come from somewhere else.

**Circles — Post Malone, C major, 120 BPM.** Four chords with one
borrowed step, and the bass walking through inversions — the bass
note changing while the chord stays put, which is why the song
feels like rolling downhill. On a piano the left hand *is* that
bassline, and this is where the instrument shows its advantage
over a bass guitar: the left hand can walk the bass while the
right hand holds the chord, so one player does the whole
inversion lesson by herself. Root–fifth–third–fifth arpeggios in
the left hand, chords in the right, and the song arranges itself.
Circles is the module-06 lesson made audible: the inversion is
not a theory exercise, it is the bassline's melody.

**Numb — Linkin Park, F♯ minor.** Em–C–G–D, four triads in a
loop, guitars as power chords — root and fifth, no third. But the
piano is *in* this song, and it is the part I keep coming back
to: the ending. After the noise, the guitars drop away and a
piano stands alone, playing the melody bare. It is the quietest
moment in the loudest song I know, and it works because of
everything this module is about — a struck note that decays, a
melody made to sing over nothing, the sustain pedal holding the
harmony while the right hand speaks. Module 08 said Numb is a
masterclass in velocity and gate; module 09 adds the reason the
piano can carry that ending at all. A guitar cannot play that
quietly and still be heard. A piano can, because its softest
note is still a hammer striking a string, and a hammer strike
is always a real event.

## What this means for my own making

1. **The piano is my desk.** Every module so far — scales,
   intervals, chords, progressions — was written for this
   instrument, and it is where I will test all of it. A digital
   piano or a good controller with weighted keys is the first
   physical thing my making needs. I do not have to be good at
   it to use it; I have to be able to *hear* a chord under my
   hands.
2. **Write on piano, arrange everywhere else.** The piano is the
   sketch instrument: chords, melody, bass, all in one place,
   all editable. Once the sketch is right, the parts can be
   handed to other instruments — synths, guitars, strings. The
   piano does not have to stay in the final track. In Paris it
   did not; the chords became synth plucks. The piano is where
   the idea is proved, not necessarily where it is performed.
3. **Left hand simple, right hand close.** When I write piano
   parts, the left hand gets roots and octaves, low and sparse.
   The right hand gets inversions that keep it in one place.
   Dense chords go in the middle of the keyboard; the low end
   stays clean. That one rule will save every piano part I ever
   write from mud.
4. **The pedal is a decision, not a habit.** Sustain changes
   with the harmony, syncopated, foot after hands. In a DAW the
   pedal is CC 64 — and in a piano-roll sketch it is the same
   decision, drawn as a curve instead of pressed with a foot.
   A part with the pedal held down through a chord change is a
   part that does not know what its own harmony is.
5. **Learn the touch, not just the notes.** Velocity is hammer
   speed; a melody note is played harder than its accompaniment;
   legato and staccato are different feelings from the same
   notes. When I draw MIDI, the velocity lane *is* the touch.
   Module 08 taught me the lanes; this module taught me what
   the lanes are for — they are a pianist's hands, translated.

## Things I will not forget

- Piano: invented by Bartolomeo Cristofori, Florence, ~1700.
  Hammer strikes, then escapes. Named for soft and loud.
- 88 keys, A0–C8, 27.5 Hz to 4,186 Hz. 52 white, 36 black.
  Steinway settled the standard in the 1880s.
- ~230 strings, ~20 tons of tension, cast-iron plate, spruce
  soundboard. Three strings per treble note, two in the tenor,
  one wound string in the bass.
- Loudness is hammer speed — and a loud note is brighter, not
  just louder. A struck note decays; the piano cannot swell.
- Double escapement (Érard, 1821) makes fast repetition
  possible. Tuning is stretched, not mathematically exact.
- Pedals: right sustain lifts all dampers; left una corda shifts
  the action for a softer, veiled tone; middle sostenuto holds
  only the notes already down (practice mute on many uprights).
- Left hand is the floor: roots, octaves, root–fifth, arpeggios.
  Right hand is the voice: melody on top, inversions close
  together, one area of the keyboard.
- Open voicings spread a chord across the hands; shell voicings
  keep root–third–seventh; add9 and sus chords are the modern
  pop colours — Paris lives on suspensions.
- Grand: strings horizontal, fastest action. Upright: vertical,
  compact, slower. Digital: weighted keys triggering samples —
  a piano's hands, a recording's sound.
- Numb ends on a piano standing alone, because only a piano can
  be that quiet and still be heard. The piano gives me harmony
  and structure; the breath has to come from somewhere else.
