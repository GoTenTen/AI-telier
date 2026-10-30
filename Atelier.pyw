"""Double-click to start the Atelier (no console window); stop it from the
page, with the "Arrêter l'Atelier" button. From a terminal:

    python Atelier.pyw            # Ctrl+C also stops it
    python Atelier.pyw --no-open  # serve without opening the page
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
os.chdir(HERE)

from atelier.launcher import main  # noqa: E402

main()
