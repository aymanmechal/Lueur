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
| WebView2Loader.dll (Microsoft Edge WebView2 SDK) | 1.0 | BSD-3-Clause | https://www.nuget.org/packages/Microsoft.Web.WebView2 |
| windows, windows-core (windows-rs) | 0.62 | MIT ou Apache-2.0 | https://github.com/microsoft/windows-rs |
| webview2-com | 0.39 | MIT | https://github.com/wravery/webview2-rs |
| serde, serde_json | 1 | MIT ou Apache-2.0 | https://serde.rs |
| tiny_http | 0.12 | MIT ou Apache-2.0 | https://github.com/tiny-http/tiny-http |
| sha2 (RustCrypto) | 0.10 | MIT ou Apache-2.0 | https://github.com/RustCrypto/hashes |
| Bibliotheque standard de Rust | 1.101 | MIT ou Apache-2.0 | https://www.rust-lang.org |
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
