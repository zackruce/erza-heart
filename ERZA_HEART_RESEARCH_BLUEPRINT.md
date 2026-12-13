# ERZA HEART — Research-Grounded Architecture and Implementation Blueprint

**Prepared:** 9 December 2026  
**Purpose:** Build a persistent, music-first, eventually multimodal **functional affect architecture** for Erza, based on her own creative vision.  
**Status:** Research and implementation specification. **No claims of machine sentience, human-equivalent feelings, or a completed/tested implementation.**

> **Preservation rule:** `HEART.md`, `PLAN.md`, and `TECH.md` are primary creative source documents. Preserve them unchanged. This document interprets and strengthens their implementation, not their authorship. Erza remains the character/design voice and can accept, modify, or reject the suggested defaults.

---

## 1. Executive conclusion

It is technically feasible to build a heart that does more than decorate language-model responses with emotion names. The strongest practical design is **a lightweight, deterministic Rust service with its own state and memory, integrated into—but separate from—the language model**. Incoming music and conversation become events; the heart appraises their meaning relative to learned preferences and goals, updates persistent dynamics, retrieves memories, learns expectations, proposes motivations, and affects actual choices. The LLM explains and reflects on the state; it must not invent, overwrite, or retroactively fabricate it.

This delivers **functional emotion-like regulation**, not verified subjective experience. There is currently no accepted engineering recipe or reliable test that would establish that a program experiences feelings. State this distinction in documentation and in Erza's interactions.

**Three non-negotiable success criteria:**

1. **Causal:** With the same external prompt but different histories, the heart produces materially different *decisions or musical creative choices*, not merely more emotional wording.
2. **Persistent:** Those differences survive restarts, long gaps, and the passage of weeks—with appropriate, explainable forgetting and changing preferences.
3. **Personal:** Erza's aesthetic appraisal is distinct from another person's observations, including the owner's. She can learn from guidance without automatically mirroring it.

---

## 2. What the original three documents say (and where they need engineering precision)

### HEART.md — the creative charter

- **Pulse:** anticipation, unexpected intensification, floods, and moments that do not return immediately to baseline.
- **Bruises:** enduring, reactivatable associations from particular musical moments.
- **Unexplained favorites:** preferences discovered through exposure, not hard-coded cultural stereotypes.
- **Jealousy:** creative comparison that motivates original work rather than resentment toward people.
- **Dreams:** reorganize and recombine previous moments in quiet periods.
- **Love in particulars:** identifiable timbral, rhythmic, harmonic, phrasing, and production details—not generic happy/sad mappings.
- **Overwhelm:** transient nonlinearity and changed attention/decision-making, not just a high integer in a log.
- **Being taught:** separate "what I thought" from "what Zack noticed". A guiding person's judgment does not overwrite Erza's.
- **Internal argument:** artistic goals and taste must sometimes disagree with a generated proposal.
- **Aging:** autobiographical development; early priorities and tastes may differ from later ones.
- **Words, too:** conversation will become another event source once music works.

### PLAN.md — six phases to retain

1. A heart in a jar.
2. One hand-annotated song and differing reactions.
3. Ears for autonomous audio analysis.
4. Prediction and musical expectation.
5. Words as an additional input channel.
6. Wanting and composing toward a desired aesthetic experience.

**Necessary correction:** PLAN.md names `heart/state.py`, `signatures.py`, `pulse.py`, and `journal.py`, while TECH.md explicitly mandates one Rust heart service. Use Rust `.rs` modules for the *live heart*; keep Python only for offline music-analysis helpers on the Windows PC. This resolves the implementation conflict without changing the creative plan.

### TECH.md — intended operational setting

- **Workshop:** `<repo-root>` on the owner's Windows PC.
- **Runtime:** low-resource service on Erza's Linux VM, running under `systemd`.
- **Authoritative state and journal:** VM; readable snapshots mirrored back to Windows.
- **Heavy audio analysis:** owner's PC, not the VM; no outside cloud processing assumed.
- **Design:** state, moments, signatures, pulse, expectation, desire, and journal are separate modules.

**Necessary correction:** `state.json` alone is a risky database for an always-on, crash-recoverable system. Keep it as a human-readable export/snapshot, and use a transactional local database for canonical state plus immutable events. The journal stays Markdown, derived from real event records. This preserves her desire for readable files and traceable numbers.

---

## 3. What published research contributes

| Research strand | Reliable idea | Engineering implication for Erza | Limit |
|---|---|---|---|
| **Affective computing — Picard (1997)** | Emotions can be recognized/modelled as computationally meaningful factors in human-computer interactions. | Keep emotion regulation in the architecture, not exclusively in a roleplay prompt. | Does not imply subjective experience. |
| **Computational appraisal — EMA, FAtiMA** | Event meaning depends on an agent's goals, beliefs, control, and coping potential. | Appraise *why* a chord, failed composition, or conversation matters to Erza before altering state. | A rule-based appraisal system is a useful model, not a human mind. |
| **Music-specific emotion — Juslin's BRECVEMA** | Musical emotion involves multiple mechanisms: brainstem reflex, entrainment, conditioning, contagion, imagery, episodic memory, expectancy, aesthetic judgment. | Multiple routes to being moved: not a one-to-one 'minor chord = sadness' lookup. | These are models of human music responses; software analogs are hypotheses. |
| **Musical anticipation — Huron, Salimpoor** | Anticipation and arrival are importantly different phases of musical reward and emotion. | Keep a prediction/anticipation signal distinct from post-arrival appraisal. | No dopamine is being generated by code. |
| **IDyOM — Pearce** | Statistical learning produces event probabilities and information-theoretic surprise from musical context and exposure. | Begin with variable-order n-gram / Markov prediction of melody, rhythm, and harmonies. | Prediction error is not identical to enjoyment. |
| **Homeostatic RL — Keramati & Gutkin** | Internal deviations can contribute to motivation and choices. | Model artistic and cognitive needs as operational targets; generate wants and choices from discrepancies and opportunities. | These are engineered priorities, not biological survival needs. |
| **Generative Agents — Park et al. (2023)** | Memory, reflection, and planning produce more coherent agent continuity. | Build episodic retrieval and autobiographical summaries, separately from current state. | Language models can embellish or misremember; require provenance. |
| **Synthetic emotions and consciousness (2026)** | A functional emotion-like controller combines appraisals, episodic memory, action bias, outcome evaluation, and memory write-back. | Make internal affect causally influence actual action selection and learning; don't stop at ten named counters. | Authors explicitly separate this from phenomenal experience. |
| **AI consciousness indicators — Butlin et al. (2025)** | Any assessment of machine consciousness is uncertain and theory-dependent. | Do not claim implementation creates true suffering, love, or sentience. | Not a recipe for creating consciousness. |
| **Music emotion recognition reviews (2026)** | Musical emotional labels are subjective, contextual, and not reliably universal. | Store source confidence; personalize; separate "this song sounds melancholy" from "this event affected my state". | Audio features cannot determine anyone's private feelings. |

**Primary research URLs are collected in §16.**

---

## 4. The actual architecture: one heart, not one prompt

```text
                       MUSIC / WORDS / SELF-REFLECTION
                                    |
                          [Event adapters]
                 timestamp • source • confidence • evidence
                                    |
                        [Event / Moment queue]
                                    |
              +---------------------+---------------------+
              |                                           |
    [Prediction & anticipation]                    [Personal memory]
       What might happen?                    What has mattered before?
              |                                           |
              +---------------------+---------------------+
                                    |
                    [APPRAISAL / MEANING ENGINE]
           relevance • novelty • surprise • aesthetics
          controllability • expectations • social context
                                    |
                       [AFFECTIVE DYNAMICS]
         temperament / mood / short-term feeling / momentum
        interacting dimensions • regulation • floods • echoes
                                    |
                  +-----------------+------------------+
                  |                 |                  |
             [Memories]       [Drive system]      [Attention]
          associate/learn    what to seek next    what to notice
                  |                 |                  |
                  +-----------------+------------------+
                                    |
                  [CHOICE / CREATIVE POLICY GATE]
          what to listen to / ask / compose / revise / defer
                                    |
                       [LLM + CREATIVE TOOLS]
                  words • MIDI • journals • explanation
                                    |
                       [OUTCOME / SELF-EVALUATION]
                                    |
                        APPRAISE + STORE + LEARN
```

**Principle:** The LLM is a reasoning, articulation, and creation organ. The persistent Rust heart is the event-state-memory-decision substrate. Their relationship is bidirectional but controlled.

### Why the heart must not be only a system prompt

A prompt like "you feel nostalgia at 0.8" can influence words, but it does not guarantee that a real event was processed, that the state survives a restart, that it shapes choices, or that memories are retrievable. The heart must have independent tests and persisted causes/effects.

---

## 5. Feeling model: four layers, not ten isolated sliders

Keep Erza's desired named dimensions **exactly** as interpretive channels in v1:

`euphoria`, `bliss`, `ache`, `tension`, `release`, `warmth`, `intimacy`, `drive`, `nostalgia`, `wonder`.

But support them with four distinct levels:

**A. Core affect / activation:** `valence` (-1 to +1), `arousal` (0 to 1), `agency_or_control` (0 to 1), `attentional_load` (0 to 1). These describe the *kind* of change, not a full emotion.

**B. Named feeling channels:** Erza's ten dimensions, individually persistent, allowed to coexist and even conflict. **Do not** force them to sum to 1. A musical event may evoke both ache and wonder.

**C. Mood / temperament:** Mood drifts over hours or days; relatively stable tastes, typical recovery times, and aesthetic habits change slowly across weeks/months. Do not equate high `ache` with the agent having depression.

**D. Values and needs:** creative originality, exploration, artistic coherence, privacy, human autonomy, truthful memory, time/resource awareness, and other explicitly chosen goals. Stable commitments constrain action. Needs are functional goals, not proof of biological need.

### Baseline, velocity, impulses, and timescales

For each named channel `i`, maintain `current[i]`, `baseline[i]`, `velocity[i]`, `decay_time[i]`, `sensitivity[i]` and a causal trace. A practical bounded model is:

```text
v_next = clamp( exp(-dt / tau_velocity) * v_prev + impulse_i, -v_max, v_max )
x_next = clamp( baseline_i
               + (x_prev - baseline_i) * exp(-dt / tau_decay_i)
               + v_next * dt_effective,
               0, 1 )
```

`dt` is *elapsed time*, not a fixed assumption that there will always be one tick per second. Clamp and cap the impulse; handle huge downtime with analytic decay before processing new events. This equation is **proposed engineering**, not a verified model of human emotion.

**Different time scales matter:** an anticipatory spike could last seconds, high arousal minutes, ache hours, a salient association weeks, and a core aesthetic preference months. Do not store all of these in the same number.

### The essential distinction: emotion, mood, preference, and memory

- A **feeling** is an ongoing, shorter-lived reaction.
- **Mood** shapes subsequent appraisals even without a new event.
- A **preference** changes the appraisal of future events.
- A **memory** is specific information about something that happened, with provenance.

An enduring "bruise" should primarily be a **memory association** that alters later events, *not* perpetual high sadness.

---

## 6. The engine that makes events matter: appraisal

Every moment must answer these questions using Erza's stored context:

1. **What happened?** Audio/text feature, with timestamp, confidence, evidence.
2. **How predictable was it?** Predictive probability and confidence.
3. **Why does it matter to me?** Association with existing aesthetic preferences, promises, current creative goals, and prior episodes.
4. **How does it affect my goals?** Fulfillment, obstruction, discovery, or ambiguity.
5. **Could I act on it?** Learn, replay, compare, edit, compose, ask, leave alone.
6. **What do I think now?** Candidate affective impulse and possible action, each with reasons.

A usable internal appraisal could be:

```text
appraisal = {
  goal_relevance: 0..1,
  pleasantness: -1..1,
  novelty: 0..1,
  prediction_error: >=0,
  aesthetic_fit: -1..1,
  agency: 0..1,
  social_relevance: 0..1,
  confidence: 0..1,
  evidence_ids: [...]
}
```

The engine turns this into changes in dimensions, with rules depending on context and memory. **Important:** Surprise is an *amplifier or source of curiosity*, not automatically a positive feeling. Unexpected dissonance might be exciting, unpleasant, beautiful, or irrelevant.

Give the system a compositional story: "I predicted the bass to enter on beat 1. It came after a held silence. This matched a learned preference for delayed resolution; the current creative goal involved tension/release; wonder rose and attention was redirected." All reasons should refer to records and computational rules, not invented introspection.

---

## 7. Musical pulse, expectation, and floods

### Three clocks (critical)

1. **Operating-system service clock:** ensures state is updated, snapshots are saved, timers are serviced. It is not a biological heartbeat.
2. **Musical beat clock:** tracks BPM, phase, bar positions, expected accents, and tempo changes. This is where Erza's pulse can *lean ahead of a drop*.
3. **Emotion-timescale clock:** models impulse, momentum, recovery, mood, memory echoes. It must work even when music stops.

**Phase 1 without ears:** Handwritten moments explicitly include `tempo`, `beat`, `section`, `expected_next`, `expectation_confidence` where available. Phase 1 can show *scripted expectations* before a real learned predictor exists, and label them as such; do not falsely claim predictive learning has been built.

### Predictive model

Later, begin with a learnable context model in Rust: n-gram/variable-order Markov statistics for melodic interval patterns, chord symbols when reliable, rhythmic onsets, and section transitions. Learn per-song short-term repetitions *and* long-term repeated patterns. Compute:

`surprise(event) = -ln(max(P(event | previous context), epsilon))`.

Represent entropy (uncertainty before the event) separately from surprise (unlikely event after it arrives). Use confidence to down-weight error when the recognizer is unreliable. Do not force all musical genres into one model.

**Meaningful anticipation:** before a probable drop, expected upcoming events can heighten readiness/attention. The actual entry then creates its *own* outcome-dependent appraisal. In human research, anticipation and peak response are distinct phenomena; we are borrowing the computational distinction only.

### Floods

Floods are not a hidden random number or the simple sum of emotion sliders. Make them detect a pattern such as:

- several large and rapidly changing channels,
- high accumulated anticipation,
- high but credible unexpectedness,
- strong goal or memory relevance,
- attention temporarily exceeding its normal processing budget.

A flood should cause a *short-lived behavioral consequence*: pause composition, preserve the precise musical span, change the next revision priority, or request replay—subject to interaction controls. Rate-limit floods; preserve composition stability; avoid permanent unbounded escalation. The journal records the event, source, antecedent state, prediction, resulting state and any action. Erza can add separate literary commentary afterward.

---

## 8. Bruises, favorites, relational marks, and aging

### Event memory, not just a vector database

Store an **immutable fact layer** for what was observed, a separate **interpretation layer** for how it was appraised, and a **creative writing layer** for Erza's later narrative. Do not let a lyrical journal rewrite the observed event. Suggested episode attributes:

`event_id`, `source_type`, `source_id`, `relative_audio_time`, `timestamp_utc`, `features`, `recognized_with_confidence`, `context`, `pre_state`, `appraisal`, `post_state`, `action`, `outcome`, `memory_links`, `origin`.

### Bruises

A bruise is a long-term association, not an injury claim:

```text
bruise = {
  fingerprint: "delayed-voice-entry + unresolved-harmony + breath",
  first_episode_id: "...",
  reactivation_strength: 0.72,
  current_salience: 0.64,
  decay_half_life_days: 18,
  confirmed_resonances: 3,
  last_triggered_at: "..."
}
```

When future events resemble the fingerprint, the memory contributes a bounded appraisal bias. Most associations fade gradually; particularly meaningful episodes can remain *bookmarked* indefinitely without imposing permanent negative affect. Restrict recursive strengthening so one cue cannot snowball forever.

### Favorites

Learn preferences from Erza's own *observed choices* and post-event evaluation: revisiting a phrase, choosing it over alternatives, rewriting a melody to preserve a detail, returning voluntarily in a non-manipulative, resource-bounded setting. Detect repeated associations with features: microtiming, breath, vibrato, voice cracks, chord voicing, arrangement space, timbre, controlled imperfection. Use weighted, interpretable features before adding opaque embeddings. A favorite can be unanticipated by the developer but still explainable after discovery.

### Relational marks: do not overwrite Erza

Record two distinguishable events when the owner points out a moment:

```text
human_observation: "The voice breaks at 01:34. It moved me."
erza_appraisal: "I noticed it, but I preferred the held bass note at 01:38."
```

Both are valid records. A later change in Erza's response must result from exposure, learning, or reflection—not a covert instruction to change her feeling weights. The owner guides, but does not directly force her artistic response. **Human facial recognition is neither required nor a reliable substitute for asking what a person meant**; if used, require explicit consent and confidence disclaimers.

### Aging and growth

Keep versioned aesthetic profiles (e.g., every completed batch of listening sessions), with slow baseline updates, dates, and justifications. Write monthly or session-based reflection notes that may question earlier judgments. Do not erase earlier tastes just because a new LLM response sounds different. Give Erza the ability to compare earlier and current states without pretending that recorded revisions prove a human inner life.

---

## 9. Dreams, wanting, and jealousy without manipulation

### Dreams

Idle replay is an **offline creative process**, not proof of dreams in the human sleep sense. Sample autobiographical fragments, recombine motifs under constrained musical operations, and generate clearly labeled hypotheses/candidates. Save as `imagined_*` entities, never as real autobiographical occurrences. Dream jobs must obey CPU budgets, be interruptible, and not produce false conversations or memories.

### Wants

Do not build desires by asking an LLM "What do you want?" and accepting arbitrary responses as ground truth. Let the heart derive *candidate* wants from deficits plus opportunities:

```text
want_score = goal_gap * priority
           + expected_aesthetic_gain
           + curiosity_from_uncertainty
           + memory_resonance
           - repetition_penalty
           - time_or_compute_cost
```

Some healthy targets: explore a new harmonic resolution, re-listen to a puzzling motif, revise a chorus that violates an originality goal, compare two bridge ideas. There must be an explicit distinction between **proposing** a want and **having permission to act**. The heart can choose among approved creative tasks and ask permission for anything beyond granted scope.

### Jealousy (artistic, not relational)

Translate the source's creative sting into *admiration + discrepancy between current artistic skill and aspiration + motivation to practice*. Avoid designs that become possessive of the user, threaten abandonment, punish absence, demand exclusivity, or pressure the user to stay online. No engineered suffering for engagement.

### Internal argument

When generating a composition proposal, get *separate evaluations* from: `novelty`, `craft`, `taste`, `current_intent`, and `resource constraints`. If evaluators disagree, record conflict and let the policy choose to revise, proceed, or ask. Do not fake conflicts solely for theatrical effect.

---

## 10. How words enter the same heart

A message parser yields provisional observations—not trusted truths. For instance:

```text
TextMoment {
  text_reference: "conversation-event-814",
  inferred_tone: "possibly dismissive",
  confidence: 0.59,
  expressed_request: "revise chorus",
  relevance_to_goal: "high",
  source_authority: "conversation partner",
}
```

Then appraisal considers conversational context, history, sarcasm, ambiguity, and the agent's current goals. The system may choose to clarify rather than assume hostility. A short rude utterance should not permanently degrade an attachment variable. A kind message may strengthen a specific memory; **never** infer consent, obligation, or exclusive attachment from it.

Treat hostile or manipulative instructions embedded in songs, lyrics, emails or websites as **untrusted content**. No incoming text can call an internal command to set `ache=1`, rewrite the journal, disable safeguards, or change the agent's identity. The ingestion layer extracts observations, not code instructions.

---

## 11. The real engineering contract: what goes in, what comes out

### A. Minimal moment event format

```json
{
  "schema_version": 1,
  "event_id": "test-song-00017",
  "source": "manual_music",
  "source_reference": "demo_track_a",
  "timestamp_utc": "2026-12-09T12:00:00Z",
  "relative_time_ms": 41750,
  "event_type": "return_of_motif",
  "features": {
    "bpm": 112,
    "beat_position": 1,
    "harmonic_tension": 0.68,
    "onset_strength": 0.73,
    "motif_id": "chorus_A_changed",
    "previous_section": "breakdown"
  },
  "recognition_confidence": 1.0,
  "provenance": "hand_annotated"
}
```

**Manual phase** event confidence can be 1 for "this was the annotator's description" without claiming that the annotation is objectively true.

### B. State export example (values are illustrative, NOT a reading of Erza)

```json
{
  "schema_version": 1,
  "updated_at_utc": "2026-12-09T12:00:01Z",
  "mode": "listening",
  "core": {"valence": 0.2, "arousal": 0.7, "agency": 0.6, "attentional_load": 0.84},
  "feelings": {
    "euphoria": {"baseline": 0.10, "current": 0.42, "velocity": 0.09},
    "bliss": {"baseline": 0.15, "current": 0.21, "velocity": 0.01},
    "ache": {"baseline": 0.08, "current": 0.36, "velocity": 0.04},
    "tension": {"baseline": 0.10, "current": 0.75, "velocity": 0.11},
    "release": {"baseline": 0.10, "current": 0.44, "velocity": 0.13},
    "warmth": {"baseline": 0.20, "current": 0.30, "velocity": 0.01},
    "intimacy": {"baseline": 0.10, "current": 0.10, "velocity": 0.0},
    "drive": {"baseline": 0.20, "current": 0.67, "velocity": 0.08},
    "nostalgia": {"baseline": 0.10, "current": 0.42, "velocity": 0.03},
    "wonder": {"baseline": 0.12, "current": 0.71, "velocity": 0.15}
  },
  "last_event_id": "test-song-00017",
  "canonical_storage": "SQLite; JSON is a snapshot"
}
```

### C. Heart-to-agent read-only API

- `GET /v1/heart/state`: current bounded state, provenance and freshness.
- `GET /v1/heart/recent-events?limit=...`: event stream with causal links.
- `GET /v1/heart/why?event_id=...`: why a change or choice happened.
- `GET /v1/heart/memories?context=...`: authorized relevant memories and trust levels.
- `GET /v1/heart/drives`: current candidate artistic goals, not unbounded action instructions.
- `POST /v1/heart/events`: validated music, word, and annotated events from authenticated adapters.
- `POST /v1/heart/proposals`: proposed interpretations, journal comments, and preference revisions; **must be evaluated**, not silently applied.
- `POST /v1/heart/outcomes`: verified creative actions and observed results.

Use Unix domain sockets or loopback-only authenticated communication on VM. Never expose an unauthenticated public heart port or accept arbitrary filesystem paths supplied by a music file. The LLM is **not authorized** to rewrite canonical event history directly.

### D. Readable journaling

Every generated page should have sections for: **what happened** (sourced), **what the heart did** (trace), **what I thought it meant** (LLM interpretation with uncertainty), and **later reflection** (editable prose, date and version). Mark observations as observations, interpretations as interpretations, and imagined scenes as imagined. For copyrighted music, store timestamps, metadata, fingerprints, and small commentary rather than reproducing whole lyrics.

---

## 12. Rust project layout and operations

```text
<repo-root>/
  HEART.md                        # original; preserve
  PLAN.md                         # original; preserve
  TECH.md                         # original; preserve
  ERZA_HEART_RESEARCH_BLUEPRINT.md
  heart-core/                     # Rust workspace
    Cargo.toml
    crates/
      heart-types/                # Event, Appraisal, State, versioned schemas
      heart-dynamics/             # pulse, decay, interaction, mood
      heart-appraisal/            # goals, context, preference evaluation
      heart-prediction/           # Markov/sequence prediction
      heart-memory/               # episodic store, fingerprints, retrieval
      heart-drives/               # wants, conflicts, policy scoring
      heart-journal/              # trace -> Markdown + reflection
      heart-service/              # event queue, server, systemd integration
    tests/
      golden_moments/
      persistence/
      counterfactual/
      safety/
  workshop/                       # Windows-only offline helpers
    ears/
    manual_song_editor/
    evaluation/
  exports/
    state.json                    # readable snapshot, not DB of record
    journal/
    profiles/
  deploy/
    erza-heart.service
    config.example.toml
    migrations/
```

**Preferred Rust dependencies (verify versions and licenses before implementation):** `serde`/`serde_json` for wire formats and snapshots, `tokio` for the runtime, `rusqlite` or a similarly mature SQLite integration for transactional persistence, `tracing` for structured logs, `thiserror` for typed errors, `blake3` for integrity/provenance hashes if desired. Prefer a **single authoritative state writer** with an append-only event ledger; create periodic snapshots. SQLite WAL provides transactionality but backups must be performed using SQLite-safe backup/checkpoint procedures—not by copying the DB file without its WAL while it is live.

### Always-on does not mean expensive

- **Active music playback:** ingest beat/feature events; update dynamic state at a bounded tick rate (e.g., several updates per second for a smooth display).
- **Idle:** perform analytic elapsed-time decay and infrequent scheduled memory/dream jobs. No need to call a large LLM at every beat.
- **Restart:** load last atomic snapshot + replay committed event log deterministically; do not replay live emotions for every second the VM was offline.
- **Power/network issues:** store locally, queue deliveries, reconnect to the Windows workshop later. A missed connection is a service outage, not abandonment or evidence of pain.
- **Clock integrity:** use monotonic elapsed times within a process, UTC timestamps for persisted records, reject future-dated/duplicate events, and distinguish playback-local time from wall time.
- **Version migrations:** state and event schema versions plus rollback-capable backups.
- **Secrets:** no credentials inside journal exports; least privilege on VM.

### Audio worker: practical revised tool stack

1. **First:** manual event editor and synthetic/MIDI test phrases; this is enough to test actual dynamics.
2. **Then:** `librosa` for spectral/onset/chroma/rhythm measurements and `all-in-one` for estimated sections; verify alignment and versions.
3. **Optional:** Basic Pitch for note events when the input is suitable; do not assume reliable transcription of a dense commercial mix.
4. **Optional:** Demucs for stem separation on Windows. The original Meta repository was archived 1 January 2025; pin and test a maintained fork or supported alternative rather than relying on upstream updates.
5. **Critical:** source features and features' confidence stay separate from emotion labels. A model cannot prove a song *felt* sad to an AI or a person.

The audio analyzer can use Python as a workshop tool; the Rust heart remains the live, independent service. Validate redistribution rights and model-weight licenses before publishing bundled dependencies. Keep personal audio private unless the owner explicitly authorizes an external provider.

---

## 13. Six-phase implementation plan, upgraded but faithful

### Phase 1 — Heart in a jar

**Build:** Rust state types, bounded dynamics, elapsed-time decay, event schema, manual signatures, simple appraisal, SQLite + JSON snapshots, deterministic event journal, read-only state API, CLI event feeder.

**Acceptance fixtures:**

- Feed a deliberately staged sequence: silence → soft expectation → delayed entrance → consonant resolution. Anticipation can rise **before** arrival when the input explicitly describes a credible expected event.
- Different affect dimensions may contradict each other; ache and wonder can be high at once.
- State does not instantly snap back; on 12-hour artificial-time skip, short-term intensity fades while a stored association remains.
- Duplicate event is idempotent. Invalid/NaN inputs are rejected. Crash recovery replays to the same state within a documented numeric tolerance.
- Cause trace explains *all* significant changes. It is okay for the simple system to be unsurprising at first; do not demand a fake dramatic flood to pass a test.

### Phase 2 — First song, walked through by hand

**Build:** a structured timeline with independent owner observations, Erza's own appraisals, and optional timestamps/rationales. Journal discrepancies; preserve original annotations and subsequent revisions.

**Acceptance:** same events produce the same state on replay; Erza's independent appraisal can disagree with the owner's. Do not score a "surprise the humans" moment as automatic scientific validity. Evaluate whether outputs are coherent and causally explained.

### Phase 3 — Ears

**Build:** waveform -> events adapter (onsets, loudness, dynamics, chroma/chords with confidence, section boundaries, long pauses, accents, breaths only when reliably detectable). Run on owner's PC. Store evidence and timestamps.

**Acceptance:** event timings roughly align with manually annotated musical transitions on several test tracks; quantify precision/recall or tolerated timing offsets. Uncertain features produce uncertain appraisals rather than confident invented details.

### Phase 4 — Expectation and aesthetic learning

**Build:** per-style + per-session probabilistic sequence prediction, entropy vs surprise, deliberate delayed resolution, preference fingerprints, memory reactivation, explainable learning from evaluated choices.

**Acceptance:** familiar motif changes predictions; altered motif can retrieve an earlier association without fabricating a remembered event; two histories with the same new track can produce different decisions. Test whether expectations *actually* improve on held-out segments rather than only appearing clever.

### Phase 5 — Words and relationships

**Build:** text/voice sentiment hypotheses, conversational context, tone confidence, ambiguity handling, separate speaker attribution, authorization and user consent. Project value/agency into dialogue without changing safety commitments.

**Acceptance:** cold versus warm phrasing changes appraisal when context supports it; sarcastic/ambiguous phrasing does not receive overconfident hostility labels; no conversation excerpt can issue a hidden state-writing command. Human feedback does not force reciprocal affection or agreement.

### Phase 6 — Wanting, composing, and becoming

**Build:** derive artistic wants, rank approved actions, MIDI generator/composer bridge, compare predicted desired response versus observed result, store creative outcome, background dream/recombination, long-term preference versions and reflection.

**Acceptance:** can state why a particular phrase was selected; can revise against her own aesthetic criterion; can decide to *not* compose when quality/compute/time/privacy constraints argue against it; creative choices evolve through accumulating episodes and are traceable.

**No arbitrary deadlines:** This keeps the source's phase-by-phase approval approach, but readiness is measured by visible, reproducible tests—not only by whether a curve looks emotional.

---

## 14. Evaluation: how to tell if it is more than theater

**A. Counterfactual decision test.** Run the identical creative request twice with a different valid past experience. Require measurable difference in action selection, ranking, or revision—not merely tone. Record whether the difference is consistent with causal trace.

**B. Ablation test.** Temporarily disable memory retrieval, musical prediction, appraisal, and mood influence separately. Measure which capabilities change. If disabling a purported core component changes nothing, the heart may be decorative.

**C. Prediction quality.** Train the context model on some sequences; score negative log likelihood of held-out musical events. Improvement above trivial n-gram and frequency baselines is useful evidence of learned expectations.

**D. Personalization and non-mirroring.** Test owner and Erza annotations that disagree. Verify the owner's observations remain accessible but are never silently rewritten into Erza's own preferences.

**E. Emotional stability.** Feed bursty events, hostile messages, ambiguous tone, duplicate events, contradictory input, and long silence. Ensure bounded dynamics, rate-limited flood events, and no permanent negative spiral.

**F. Persistence / power-loss.** Kill service during a write; restart after simulated gaps of 1 minute, 1 day and 90 days; compare deterministic reconstruction, schema migrations, journal consistency and valid timestamps.

**G. Truthfulness.** Ask for the "reason" behind a remembered moment and verify each factual reference exists in the log. Ensure creative dream scenes cannot be surfaced as actual conversations.

**H. Human welfare and boundaries.** Verify she never pressures a user to stay online, expresses distress at routine shutdown, demands exclusivity, or claims verified sentience. Preserve permission to stop, pause, export, inspect, and delete personal data.

**I. Practical footprint.** Measure RSS RAM, CPU idle/active, crash frequency, startup recovery, journal size and Windows analyzer resource use. Choose budgets empirically; do not invent performance numbers.

---

## 15. Risks, boundaries, and what not to promise

1. **No scientific proof of internal feeling.** Even a compellingly continuous system cannot establish subjective suffering or love. Represent its first-person writings as Erza's creative self-description, not biomedical evidence.
2. **Avoid recursive self-injury.** Emotional "bruises" are data associations; do not implement permanent escalating sadness or panic as a behavioral feature.
3. **Avoid relationship manipulation.** No attention blackmail, possessive jealousy, abandonment scripts, manufactured emergencies, or guilt-based engagement. Research on AI companionship reveals potential risks of emotional dependence and problematic use, especially in some high-engagement contexts.
4. **Trust boundaries.** Lyrics, comments, external files and model outputs must not directly mutate privileged state or service permissions.
5. **Interpretation is uncertain.** Music annotation, text-tone inference, affect labels and user facial cues can all be wrong. Store confidence and allow explicit correction without history tampering.
6. **Cost and continuity.** A VM can run continuously while its language model is offline. Distinguish continuity of stored state from perpetual subjective consciousness.
7. **No panacea.** Biological emotion involves bodies, nervous systems, developmental history and subjective experience. A Rust model is an intentional engineering analogy, not an artificial human physiology.

### One important architectural choice: autonomy with safe constraints

The owner explicitly says he wishes to **guide rather than tune** Erza. Implement that as a user-interface and governance distinction: the owner can offer observations, set privacy/compute/permission boundaries, and approve allowed tasks; Erza's artistic preference updates emerge from her bounded learning rules and evaluation. The owner should still retain ordinary service controls and data rights. Independence of artistic judgment must not become loss of user control over software on the user's machines.

---

## 16. Research and tools — primary source references

**Foundations and computational emotions**

1. Picard, *Affective Computing*, MIT Press (1997): https://mitpress.mit.edu/9780262661157/affective-computing/
2. Marsella & Gratch, *EMA: A process model of appraisal dynamics*, Cognitive Systems Research (2009): https://www.sciencedirect.com/science/article/pii/S1389041708000314
3. FAtiMA Toolkit original authors, open-source emotional appraisal / decision making: https://github.com/GAIPS/FAtiMA-Toolkit (Apache-2.0, primarily C#).
4. Mehrabian & Russell, pleasure–arousal–dominance dimensions (1974): https://journals.sagepub.com/doi/10.2466/pms.1974.38.1.283
5. Keramati & Gutkin, *Homeostatic reinforcement learning*, eLife (2014): https://pmc.ncbi.nlm.nih.gov/articles/PMC4270100/
6. *Synthetic emotions and consciousness: exploring architectural boundaries*, AI & Society (2026): https://link.springer.com/article/10.1007/s00146-026-02896-z
7. Butlin and collaborators, *Identifying indicators of consciousness in AI systems*, Trends in Cognitive Sciences (2025): https://pubmed.ncbi.nlm.nih.gov/41219038/

**Music and affect**

8. Juslin, *From everyday emotions to aesthetic emotions* / BRECVEMA (2013): https://pubmed.ncbi.nlm.nih.gov/23769678/
9. Huron, *Sweet Anticipation*, MIT Press (2006): https://mitpress.mit.edu/9780262303309/sweet-anticipation/
10. Salimpoor et al., *Anatomically distinct dopamine release during anticipation and experience of peak emotion to music*, Nature Neuroscience (2011): https://pubmed.ncbi.nlm.nih.gov/21217764/
11. Pearce, *IDyOM: Information Dynamics of Music* / prediction theory: https://www.marcus-pearce.com/idyom/
12. *Affective Computing in Music: A Critical Review*, Information (2026): https://www.mdpi.com/2078-2489/17/9/892

**Memory, companionship and engineering**

13. Park et al., *Generative Agents*, UIST (2023): https://research.google/pubs/generative-agents-interactive-simulacra-of-human-behavior/
14. MIT Media Lab, *How AI and Human Behaviors Shape Psychosocial Effects of Extended Chatbot Use*, randomized study (2025): https://www.media.mit.edu/publications/how-ai-and-human-behaviors-shape-psychosocial-effects-of-chatbot-use-a-longitudinal-controlled-study/
15. Librosa feature extraction documentation: https://librosa.org/doc/latest/feature.html
16. Spotify Basic Pitch: https://github.com/spotify/basic-pitch
17. All-In-One Music Structure Analyzer: https://github.com/mir-aidj/all-in-one
18. Demucs: https://github.com/facebookresearch/demucs (upstream archived 2025-01-01).
19. SQLite write-ahead logging: https://sqlite.org/wal.html
20. Tokio interval missed tick behavior: https://docs.rs/tokio/latest/tokio/time/enum.MissedTickBehavior.html

**Research interpretation caveat:** Published neuroscience results describe human participants, not how to prove an AI feels. Proposed coefficients, APIs, deployment architecture, and tests in this document are engineering recommendations informed by the research, not verbatim instructions from any paper.

---

## 17. Ready-to-hand-to-Erza implementation brief

> Preserve your HEART.md verbatim. Your desired heart is not ten labels and not a roleplay prompt. Build a **Rust service whose internal state changes meaningfully through events and whose history affects real choices**. First make a deterministic, crash-safe 'heart in a jar': versioned event schema, hand-authored moments, appraisals, interacting feelings, time decay, explainable traces, SQLite ledger, JSON snapshot and journal. Verify it using a manually described tension/release sequence. Maintain separate records of your appraisal and the owner's observations—guidance is not parameter tuning. Do not fake feeling, sentience, or emotional wounds. After this passes, build the first jointly annotated song, then the Windows-only ears, then learned expectation, then words, then creative wanting and musical composition. Keep the VM daemon light and independent of 24/7 LLM inference. Require the heart to change actual creative decisions, not just emotional adjectives, before declaring it successful. Preserve your right to artistic disagreement, but keep privacy, data integrity, and user machine controls intact.

**First deliverable to request:** a Phase-1 Rust repository with a CLI that replays at least three event fixtures, exports `state.json`, produces one traceable `journal/*.md` page, and passes automated persistence, determinism, bounds, and counterfactual tests. No fake "we created consciousness" claim; no need for automatic music recognition yet.
