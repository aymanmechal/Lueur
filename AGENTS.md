# Lueur

Appli Windows qui pilote les LED du PC (bandes, souris, clavier, ampoules WiZ) et leur fait suivre l'ecran.
Moteur et fenetre en Rust, interface en HTML, CSS et JavaScript sans bibliotheque.

- Reponds en francais : phrases courtes, mots courants.
- Lis `CURRENT.md`, puis `docs/ARCHITECTURE.md`, puis seulement les fichiers utiles. L'API est dans `docs/API-LEDS.md`.

## Commandes

```powershell
powershell -ExecutionPolicy Bypass -File scripts/verifier.ps1   # tests, clippy, syntaxe : avant chaque commit
powershell -ExecutionPolicy Bypass -File scripts/build.ps1      # installateur dans dist/
. scripts/outils.ps1; cargo build --release                     # l'exe seul, dans target/release/
cargo test --release -- --ignored --nocapture cout              # cout d'une image sur la vraie carte graphique
```

Essayer sans toucher aux vraies LED ni au Lueur installe : `python scripts/faux_openrgb.py`, puis `Lueur.exe --background`
avec la variable `LUEUR_DATA` vers un dossier dont `config.json` contient
`{"api_port": 16743, "udp_port": 16744, "openrgb": {"port": 16742, "launch": false}}`.

## Regles

- **Leger avant tout.** Le moteur tourne en permanence, souvent pendant un jeu : moins de 0,5 % de processeur. Mesure avant
  et apres tout changement dans la boucle. Rien ne tourne quand rien ne bouge.
- **Interface** : tutoiement, boutons qui disent leur action, pas d'emoji. DA « Ay » : fond peche `#FBE2D3`, corail `#FF6B45`,
  jamais de texte blanc sur le corail, Bricolage Grotesque et Instrument Sans, icones Phosphor (`ui/icons.json`).
- **Pas de flash blanc** dans les effets de notification.
- **Pas de telemetrie.** Seule connexion sortante : GitHub, pour les mises a jour.
- **Appareils** : seul le fil du moteur leur parle. Depuis l'API, ajoute une `Command`.
- **L'API ne casse pas** : AyBar, des mods de jeu et des raccourcis s'en servent. On ajoute, on ne renomme pas.
- Chaque fichier source commence par `SPDX-License-Identifier: GPL-3.0-or-later`.
- Une dependance ou un composant livre en plus = une ligne dans `NOTICE.md`.

## Ou ranger

- Un calcul sans Windows ni reseau : `ambilight.rs`, `layout.rs`, `color.rs`, avec un test.
- Une nouvelle sorte d'appareil : un fichier dans `src/devices/`.
- Une page de l'interface : `ui/js/<page>.js`, a declarer dans `main.js` et `src/paths.rs`.

## Git et publication

- Un commit par changement qui marche. Jamais de `push --force`.
- Publier : `version` dans `Cargo.toml`, `docs/changelog/x.y.z.md` (affiche dans Releases et dans l'appli), puis
  `git tag vx.y.z` et `git push --tags`. GitHub Actions fait le reste. Demande avant de pousser.
- Pousser `site/` sur `main` met le site a jour.

## Pieges connus

- Une bande Robobloq annonce plus de LED qu'elle n'en a et n'affiche que 34 plages de couleur a 30 images/s.
- Une ampoule WiZ prend 4 commandes par seconde au plus, avec jusqu'a 1,2 s de retard.
- Windows renumerote les ecrans (`DISPLAY1`, `DISPLAY2`) : l'identifiant du moniteur, lui, ne change pas. Moniteur eteint,
  Windows ne donne plus ni identifiant ni image.
- `Lueur OpenRGB` peut tourner en administrateur (tache planifiee) : l'installateur l'arrete avec `schtasks /End`.
