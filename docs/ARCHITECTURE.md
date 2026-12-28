# Architecture de Lueur

Un seul programme, `Lueur.exe` (Rust), dans deux roles :

- **Moteur** (`Lueur.exe --background`) : lance au demarrage de Windows (cle `HKCU\...\Run`). Il lit l'ecran, calcule
  les couleurs, parle aux appareils, sert l'API locale et affiche l'icone pres de l'horloge.
- **Fenetre** (`Lueur.exe`, ou `--window <onglet>`) : une WebView2 qui affiche l'interface servie par le moteur, par de
  simples requetes HTTP. Fermee, elle ne coute rien. Reduite, elle s'arrete.

OpenRGB (livre dans `openrgb\`) tourne a cote, en serveur sans interface (`--server --server-port 6742`).

## Fichiers

| `src/` | Role |
|---|---|
| `main.rs` | Point d'entree, lancement des fils |
| `engine.rs` | Boucle principale, etat partage (`State`), melange ambiance + effets + images recues |
| `capture.rs` | Duplication d'ecran DXGI, reduction par la carte graphique (mipmaps en lumiere) |
| `ambilight.rs` | De l'image reduite a la couleur de chaque LED : zones, bandes noires, lissage. Calcul pur |
| `layout.rs` | Plan du bureau : place de chaque LED, bord d'ecran qu'elle lit, axes et zones des effets. Calcul pur |
| `effects.rs` | Effets JSON : 12 types de calques, fichiers dans `%APPDATA%\Lueur\effets` |
| `color.rs` | Lecture des couleurs, lumiere, blanc, saturation |
| `devices/` | `mod.rs` : les appareils vus par le moteur ; `openrgb.rs` : protocole reseau et lancement ; `wiz.rs` : ampoules |
| `api.rs` | Routes HTTP, UDP, controle d'origine |
| `notifications.rs` | Notifications Windows (base lue par `winsqlite3.dll`), relais d'AyBar |
| `config.rs`, `paths.rs`, `log.rs` | Reglages, dossiers et fichiers embarques, journal |
| `screens.rs`, `system.rs` | Ecrans branches ; registre, theme, processus, composants du PC |
| `shell.rs`, `window.rs` | Icone, arret et veille du PC ; fenetre WebView2 |
| `updater.rs` | GitHub Releases : verification, telechargement, SHA-256, installation |

`ui/` : `index.html`, `app.css`, et un module par page dans `js/` (`base.js` est partage). Tout est embarque dans l'exe.

## Un tour du moteur (`Engine::turn`)

1. Connexion a OpenRGB et demandes en attente (`State::commands`).
2. **Ecran** : Windows signale une nouvelle image ; la carte graphique la reduit a environ 240 x 135 ; `ambilight::read`
   donne la lumiere voulue par LED ; `ambilight::follow` en rapproche la lumiere affichee.
3. **Couleurs** (`State::compose`) : ambiance ou couleur fixe, puis image recue, luminosite, effets par priorite.
4. **Envoi** a chaque appareil, a son rythme, seulement si quelque chose a change.
5. **Attente** : si rien ne bouge, le moteur dort jusqu'a la prochaine image de Windows ou jusqu'au prochain reglage.

Le verrou sur `State` n'est jamais tenu pendant une capture ou un envoi. Seul le fil du moteur parle aux appareils :
le reste du programme passe par `State::commands`. Apres un changement de `State`, appelle `Hub::changed`.

## Unites

- Une couleur envoyee va de 0 a 255 et vaut de la **lumiere** : une LED a 128 eclaire deux fois moins qu'a 255.
- L'ambilight calcule en lumiere de 0 a 1. L'ecran, lui, est en sRGB : `color::srgb_to_light` fait le passage.
- Positions en pixels du bureau Windows (ecran principal en 0,0).

## Donnees

`%APPDATA%\Lueur\` : `config.json`, `effets\*.json`, `lueur.log` (512 Ko, 1 sauvegarde), `pc-components.log`, `webview\`.
Un effet livre n'est copie qu'une fois (`.effets-installes`) : supprime, il ne revient pas.
Le champ `schema` de `config.json` dit sa version ; `config::from_value` reprend les anciennes.

## Construction et publication

- `scripts/outils.ps1` : Rust « gnu » et w64devkit (assembleur, windres), sans Visual Studio.
- `scripts/build.ps1` : `cargo build` -> OpenRGB 1.1 (empreinte verifiee) -> Inno Setup -> `dist/Lueur-Setup-x.y.z.exe`.
- `.github/workflows/release.yml` : un tag `vx.y.z` construit et publie. `verification.yml` : tests sur `main`.
- Site : `site/`, publie sur GitHub Pages par `.github/workflows/site.yml`.
