"""Transcribe Paris to MIDI with Basic Pitch (ONNX backend, no TensorFlow)."""
import sys
from pathlib import Path
HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
_venv_sp = ROOT / "tools-env" / "Lib" / "site-packages"
if _venv_sp.is_dir(): sys.path.insert(0, str(_venv_sp))
from basic_pitch.inference import predict
from basic_pitch import ICASSP_2022_MODEL_PATH

SRC = sys.argv[1] if len(sys.argv) > 1 else str(ROOT / "paris.mp3")
OUT = sys.argv[2] if len(sys.argv) > 2 else str(HERE / "paris-transcription.mid")

_, midi_data, note_events = predict(SRC, ICASSP_2022_MODEL_PATH)
midi_data.write(OUT)
print("notes:", len(note_events))
print("wrote:", OUT)
