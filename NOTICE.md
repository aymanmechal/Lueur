# Lueur - mentions et composants tiers

Lueur  Copyright (C) 2026  Ayman
SPDX-License-Identifier: GPL-3.0-or-later

Ce programme est un logiciel libre : tu peux le redistribuer et/ou le modifier selon les termes de la
GNU General Public License version 3 ou (a ton choix) toute version ulterieure. Il est fourni SANS AUCUNE
GARANTIE. Texte complet : fichier `LICENSE`.

Editeur : NON FOURNI (projet personnel d'Ayman, pas de societe).

## Composants livres avec Lueur

| Composant | Version | Licence | Source |
|---|---|---|---|
| OpenRGB (programme separe, lance par Lueur) | 1.1 (8e16de2) | GPL-2.0-or-later | https://gitlab.com/CalcProgrammer1/OpenRGB |
| openrgb-python | 0.3.8 | GPL-3.0 | https://github.com/jath03/openrgb-python |
| dxcam | 0.3.0 | MIT | https://github.com/ra1nty/DXcam |
| NumPy | 2.5.5 | BSD-3-Clause | https://numpy.org |
| pywebview | 6.2.1 | BSD-3-Clause | https://github.com/r0x0r/pywebview |
| pystray | 0.19.5 | LGPL-3.0 | https://github.com/moses-palmer/pystray |
| Pillow | 13.0.0 | MIT-CMU (HPND) | https://python-pillow.org |
| Python (environnement d'execution, PyInstaller) | 3.14 | PSF-2.0 | https://www.python.org |
| PyInstaller (chargeur) | 6.22.3 | GPL-2.0 avec exception bootloader | https://pyinstaller.org |
| Bricolage Grotesque | - | OFL-1.1 | https://github.com/ateliertriay/bricolage |
| Instrument Sans | - | OFL-1.1 | https://github.com/Instrument/instrument-sans |
| Phosphor Icons | - | MIT | https://phosphoricons.com |

OpenRGB est livre tel quel, non modifie, dans le dossier `openrgb\` de l'installation, avec sa licence.
Son code source correspondant est disponible a l'adresse ci-dessus (version 1.1, commit 8e16de2).

Le pilote PawnIO (detection carte mere / RAM) n'est pas livre : s'il manque, Lueur propose de
l'installer depuis ses releases officielles (https://github.com/namazso/PawnIO.Setup), apres verification de sa signature.

## Ce que Lueur ne fait pas

Pas de telemetrie, pas de compte, pas de publicite, pas de collecte de donnees. Seule connexion sortante :
la verification des mises a jour sur GitHub, desactivable.
