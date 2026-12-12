"""Entry point of ``python -m matting``: hands the arguments to ``matting.cli.main``.

Responsibility
    Only the process boundary: the exit status is ``cli.main``'s return value.

How it fits
    ``tools/matting/run`` starts ``python -m matting`` inside the contained environment.

Invariants
    - Nothing here but the call; all behaviour lives in ``cli``.
"""

import sys

from matting.cli import main

sys.exit(main(sys.argv[1:]))
