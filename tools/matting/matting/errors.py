"""The typed errors of the matting tool.

Responsibility
    One exception class per kind of failure, all under ``MattingError``, so that the command line
    reports every failure with its cause and a caller can tell them apart (charter §1.1: no silent
    failures, typed errors in place of strings).

How it fits
    Every module raises these and nothing else on purpose; ``cli.main`` turns a ``MattingError``
    into one ``matting: error:`` line and a nonzero exit status.

Invariants
    - A message names the file, value or command that failed and what was expected.
"""


class MattingError(Exception):
    """Base class of every failure the tool reports."""


class BakerError(MattingError):
    """The ``asset_baker`` binary is missing, failed, or printed something unexpected."""


class DecodeError(MattingError):
    """The canonical decode of a clip could not be read back as the frames it announced."""


class ParameterError(MattingError):
    """A parameter is malformed or outside its range."""


class SourceError(MattingError):
    """An alpha source is unknown, or returned alpha of the wrong shape, type or range."""


class RecordError(MattingError):
    """A value cannot be written into ``plates.ron`` (an identifier, a hash or a string)."""


class PlateSetError(MattingError):
    """A plate set could not be written, or a different one already holds its directory."""


class VerifyError(MattingError):
    """``asset_baker plates verify`` refused a plate set; the message carries its figures."""


class ModelError(MattingError):
    """A model's vendored code, weights or libraries are missing or differ from their pins (stop
    rule S-P2: a mismatch stops the run; nothing is re-pinned to what was found)."""
