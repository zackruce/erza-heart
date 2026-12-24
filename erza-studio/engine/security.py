"""
Centralized path containment and plugin parameter allowlisting for Erza Studio v2.

Stdlib-only security helpers used across asset resolvers, VST3 loading,
plugin parameter application, and export/mirror output paths.
"""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from pathlib import Path, PurePosixPath, PureWindowsPath
from typing import Any


class PathContainmentError(ValueError):
    """Raised when an untrusted path escapes its allowed root directory."""


class PluginParameterError(ValueError):
    """Raised when a score attempts to write a disallowed plugin attribute."""


_FORBIDDEN_PLUGIN_ATTRS: frozenset[str] = frozenset(
    {
        "raw_state",
        "preset_data",
        "name",
        "plugin_name",
        "path_to_plugin_file",
        "is_instrument",
        "is_effect",
        "parameters",
    }
)


def validate_untrusted_relpath(raw: str, *, label: str = "path") -> Path:
    """
    Validate an untrusted relative asset path or filename.

    Rejects empty strings, NUL bytes, absolute POSIX/Windows paths, Windows
    drive prefixes (e.g. 'C:foo'), UNC paths, and parent traversal ('..').
    """
    if not isinstance(raw, str):
        raise PathContainmentError(f"Invalid {label}: expected string path")
    text = raw.strip()
    if not text:
        raise PathContainmentError(f"Invalid {label}: path must not be empty")
    if "\x00" in text:
        raise PathContainmentError(f"Invalid {label} {raw!r}: NUL byte not allowed")
    if text.startswith(("/", "\\")):
        raise PathContainmentError(f"Invalid {label} {raw!r}: absolute paths are not allowed")

    win_path = PureWindowsPath(text)
    posix_path = PurePosixPath(text.replace("\\", "/"))
    if win_path.is_absolute() or win_path.drive or posix_path.is_absolute():
        raise PathContainmentError(f"Invalid {label} {raw!r}: absolute or drive-qualified paths are not allowed")

    parts = [p for p in posix_path.parts if p != "."]
    if not parts:
        raise PathContainmentError(f"Invalid {label} {raw!r}: path resolves to empty relative path")
    if any(part == ".." for part in parts):
        raise PathContainmentError(f"Invalid {label} {raw!r}: parent traversal ('..') is not allowed")

    return Path(*parts)


def ensure_within_roots(
    path: Path,
    roots: Sequence[Path],
    *,
    label: str = "path",
    allow_nonexistent: bool = False,
) -> Path:
    """
    Resolve `path` canonically (following symlinks) and verify it stays strictly
    within at least one directory in `roots`.
    """
    resolved_roots = [Path(r).resolve() for r in roots]
    if not resolved_roots:
        raise PathContainmentError(f"No allowed root directories configured for {label}")

    candidate = Path(path)
    resolved = candidate.resolve()

    contained = any(resolved == root or resolved.is_relative_to(root) for root in resolved_roots)
    if not contained:
        roots_str = ", ".join(str(r) for r in resolved_roots)
        raise PathContainmentError(
            f"Blocked {label} {str(path)!r}: resolved path {str(resolved)!r} escapes allowed root(s) [{roots_str}]"
        )

    if not allow_nonexistent and not resolved.exists():
        raise FileNotFoundError(f"{label} not found: {resolved}")

    return resolved


def apply_plugin_params(
    plugin: Any,
    params: Mapping[str, Any] | None,
    *,
    plugin_name: str = "plugin",
) -> None:
    """
    Apply score-supplied parameter overrides strictly to keys present in
    `plugin.parameters`, rejecting internal attributes such as `raw_state`,
    `preset_data`, and dunder/private keys before calling `setattr`.
    """
    if not params:
        return
    if not isinstance(params, Mapping):
        raise PluginParameterError(
            f"Invalid parameter map for {plugin_name}: expected mapping, got {type(params).__name__}"
        )

    allowed = getattr(plugin, "parameters", None)
    if not isinstance(allowed, Mapping):
        raise PluginParameterError(
            f"Cannot apply parameter overrides to {plugin_name}: plugin does not expose a parameters mapping"
        )

    # Validate all keys before mutating any attribute on the plugin.
    validated: list[tuple[str, Any]] = []
    for key, value in params.items():
        if not isinstance(key, str) or not key:
            raise PluginParameterError(f"Invalid parameter key {key!r} for {plugin_name}")
        if key.startswith("_") or key in _FORBIDDEN_PLUGIN_ATTRS or key not in allowed:
            raise PluginParameterError(
                f"Disallowed plugin parameter {key!r} for {plugin_name} "
                f"(allowed: {sorted(str(k) for k in allowed.keys())})"
            )
        validated.append((key, value))

    for key, value in validated:
        setattr(plugin, key, value)
