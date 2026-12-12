"""The Space Scuffle matting tool: committed clip in, alpha plates out (plan
docs/plans/2026-12-09-grey-backdrop-ml-matting.md, D-1 to D-3, Amendment 3 §A3.9).

Responsibility
    The package turns one committed grey-backdrop clip into a plate set: one 8-bit alpha plane per
    source frame and a ``plates.ron`` record that ``asset_baker`` verifies (P-1 to P-8) and unmixes
    colour from. The tool owns the alpha; the baker owns the colour (D-1, owner decision O-3).

How it fits
    ``decode`` reads the baker's canonical decode (``asset_baker decode-frames``), ``backdrop`` fits
    the backdrop, an alpha source from ``sources`` gives the subject alpha, ``haze`` adds soft effects
    and chokes the edge, ``plates`` writes the plate set and its record, ``preview`` writes the
    review sheets outside the plate set, and ``pipeline`` runs them in that order and ends with
    ``asset_baker plates verify``. ``cli`` is the command line; ``tools/matting/run`` the contained
    environment it runs in (owner rule O-5).

Invariants
    - No module writes colour into a plate set; previews never go into one.
    - No Rust crate depends on this package; the package calls the baker binary, never the reverse.
    - Every failure raises a ``errors.MattingError`` subclass; nothing falls back silently.
"""

TOOL_ID = "space-scuffle-matting"
"""The tool's identifier in every record it writes (``tool.id``)."""

__version__ = "1.0.0"
"""The tool's version (``tool.version``); equal to ``pyproject.toml``'s, which a test asserts."""
