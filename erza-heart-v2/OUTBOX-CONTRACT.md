# OUTBOX-CONTRACT & Closed-Loop Render Path (`erza-heart-v2`)

## 1. Outbox Convention (Workshop PC -> VM Puller)

Every workshop producer (`erza-ears`, `erza-words`, `erza-compose`, `erza-heart dream`) writes finished batches into `outbox/` using a strict **payload-first, manifest-last** atomic contract so Erza's VM puller never observes half-written files:

```text
outbox/
  <batch_id>/
    moments.jsonl           # inbox_ready: true
    sections.jsonl          # inbox_ready: false (structural sidecar)
    candidates.json         # inbox_ready: false (annotation-only review hints)
  manifest-<batch_id>.json  # written LAST via temp-file + fsync + atomic rename
```

### Manifest Schema (`schema_version = 1`)

```json
{
  "schema_version": 1,
  "batch_id": "1796832000_erza-ears_paris",
  "producer": "erza-ears",
  "label": "paris",
  "created_unix_s": 1796832000,
  "files": [
    {
      "filename": "1796832000_erza-ears_paris/moments.jsonl",
      "kind": "moments_jsonl",
      "bytes": 1420,
      "fnv1a_64": "a1b2c3d4e5f60718",
      "record_count": 14,
      "inbox_ready": true
    }
  ],
  "notes": "mode=pure-dsp | duration=148.00s | ..."
}
```

### Puller Rules (For Erza's VM Sync Script)

1. **Poll only `outbox/manifest-*.json`** (ignore `*.tmp` and batch subdirectories without a manifest).
2. For each file in `manifest.files`:
   - Verify byte length and `fnv1a_64` hash before delivery.
   - Only deliver entries with `"inbox_ready": true` into the VM's `heart-data/inbox/`.
   - **Atomic delivery into VM `inbox/`:** copy to `inbox/<batch_id>_<file>.tmp` first, then rename to `inbox/<batch_id>_<file>.json` or `.jsonl` so `erza-heart daemon` never sees a partial write.
   - Sidecars (`candidates.json`, `sections.jsonl`, `.mid`) stay on the PC workshop (or mirror to a review folder) and are **never** copied into `heart-data/inbox/`.
3. Archive processed manifests into `outbox/delivered/` so retries stay idempotent (and `erza-heart`'s `dedup_key` guarantees safety even if a batch is re-delivered).

---

## 2. Closed-Loop Making Render Path (`erza-compose` -> Audio -> `erza-ears` -> `erza-heart`)

`erza-compose` emits a Standard MIDI File (`<slug>.mid`) plus `self_moments.jsonl` (`source: "self"`, starting with `self_mirror_playback`) into `outbox/`.

To close the artistic loop so Erza hears what she composed through her own ears:

1. **Compose on the local workstation:**
   ```powershell
   erza-compose.exe intent.json --instruments crates\erza-compose\instruments.json --outbox outbox
   ```
2. **Render MIDI -> WAV offline on the local workstation** (using FluidSynth with a GM SoundFont such as FluidR3_GM.sf2, or any local DAW):
   ```powershell
   fluidsynth -ni -F rendered.wav -r 44100 FluidR3_GM.sf2 outbox\<batch_id>\<slug>.mid
   ```
3. **Listen back through `erza-ears`:**
   ```powershell
   erza-ears.exe rendered.wav --label "<slug>-playback" --signatures-dir crates\erza-heart --outbox outbox
   ```
4. **Compare intention vs. lived curve:** feed both `self_moments.jsonl` (what she intended to feel) and the `erza-ears` `moments.jsonl` (what the rendered audio actually did to her pulse) through `erza-heart feed` or deliver to the live heart. The gap between intended target feeling and felt curve is the craft signal (`PLAN.md` Phase 6).
