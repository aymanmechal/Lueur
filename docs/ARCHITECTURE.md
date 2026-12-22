# Architecture de Lueur

Deux processus au plus, tous deux `Lueur.exe` :

- **Moteur** (`Lueur.exe --background`) : lance au demarrage de Windows (cle `HKCU\...\Run`).
  Capture l'ecran, calcule les couleurs, parle a OpenRGB, sert l'API locale, affiche l'icone pres de l'horloge.
- **Fenetre** (`Lueur.exe`, ou `--window <onglet>`) : une WebView2 (pywebview) qui affiche `ui/index.html`
  servi par le moteur. Elle ne fait rien d'autre que des appels HTTP au moteur. Fermee, elle ne coute rien.

OpenRGB (livre dans `openrgb\`) tourne a cote en serveur sans interface (`--server --server-port 6742`).

## Modules (`lueur/`)

| Fichier | Role |
|---|---|
| `__init__.py` | `VERSION`, depot GitHub, ports (API 6743, UDP 6744, OpenRGB 6742) |
| `main.py` | Point d'entree : `--background`, `--window`, `--quit` |
| `paths.py` | Ressources (dans l'exe ou le depot), donnees `%APPDATA%\Lueur`, journal tournant |
| `config.py` | Valeurs par defaut, profils `leger` / `equilibre` / `cine`, reglages par appareil, sauvegarde |
| `engine.py` | `Hub` : boucle principale, roles des appareils, veilleurs (video plein ecran, notifications, ecrans) |
| `capture.py` | Capture DXGI (dxcam) par ecran, echantillonnage des bords par sommes cumulees |
| `layout.py` | Plan du bureau : ecrans, placement `frame` (autour d'un ecran) ou `spot` (pose), axes des effets |
| `effects.py` | Effets JSON : 12 types de calques, cible par appareil, fichiers dans `%APPDATA%\Lueur\effets` |
| `devices.py` | `Bus` / `Dev` : lancement et connexion OpenRGB, envoi des couleurs, limite d'images/s par appareil |
| `power.py` | Fenetre invisible qui recoit l'arret et la veille de Windows : le moteur eteint les LED, puis les rallume au reveil |
| `api.py` | Serveur HTTP local + ecoute UDP (images brutes). Controle d'origine, routes sensibles en POST |
| `updater.py` | GitHub Releases : verification, telechargement, controle SHA-256, installation `/VERYSILENT /UPDATE` |
| `system.py` | Demarrage auto, relance de soi-meme, activation des composants du PC (PawnIO + tache admin) |
| `tray.py`, `window.py` | Icone de notification (pystray) et fenetre (pywebview) |

## Flux d'une image

`engine.Hub.run` (fil `engine`) : pour chaque appareil selon son role
(`sync` = ambilight, `color` = couleur fixe, `effects` = effets seulement, `off`) :
capture -> echantillons des zones du plan -> lissage / saturation / gamma -> luminosite -> effets par-dessus
(priorites, canaux ; a la luminosite de l'utilisateur, ou a 100 % avec `full`) -> `Dev.send` (limite fps). OpenRGB n'est pas thread-safe : toute action
venant de l'API passe par `Hub.pending`, executee dans le fil du moteur.

## Donnees

`%APPDATA%\Lueur\` : `config.json`, `effets\*.json`, `lueur.log` (512 Ko, 1 sauvegarde),
`pc-components.log`. Un effet livre n'est copie qu'une fois (`.effets-installes`) : supprime, il ne revient pas.

## Construction et publication

- `scripts/build.ps1` : PyInstaller (`lueur.spec`, mode dossier) -> OpenRGB 1.1 (empreinte verifiee) ->
  Inno Setup (`installer/lueur.iss`) -> `dist/Lueur-Setup-x.y.z.exe` + `SHA256SUMS.txt`.
- Publication : changer `VERSION`, ecrire `docs/changelog/x.y.z.md`, pousser le tag `vx.y.z`.
  `.github/workflows/release.yml` construit et publie (installateur, SHA256SUMS, SBOM CycloneDX).
- Site : `site/` publie sur GitHub Pages par `.github/workflows/site.yml`.
