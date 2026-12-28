<img src="ui/logo.svg" width="64" alt="">

# Lueur

Lueur pilote les LED de ton PC depuis une seule petite appli : bandes derriere l'ecran (ambilight),
souris, clavier, manette, RAM, carte mere, carte graphique, tout ce qu'OpenRGB sait gerer.
Tu places chaque appareil sur un plan de ton bureau, et l'ambilight et les effets suivent leur vraie position.
Fait par Ayman.

[Installer](#installer) - [Ce que ca consomme](#ce-que-ca-consomme) - [Vie privee](#vie-privee) - [Pour ton IA](#pour-ton-ia) - [In English](#in-english)

## Ce que tu as

- **Trois profils.** *Leger* (doux et discret), *Equilibre*, et *Cine* (vif et immediat) pour les films et les series. Lueur passe en Cine tout seul quand une video est en plein ecran.
- **Le plan de ton bureau.** Glisse tes ecrans, ta tour, ton clavier, ta souris : l'ambilight prend la couleur
  du bord d'ecran le plus proche de chaque appareil.
- **L'ecran que tu veux.** Chaque appareil suit l'ecran ou il est pose, ou tous suivent celui que tu choisis.
- **Ampoules WiZ.** Pilotees par ton reseau, avec leurs vraies LED blanches pour les blancs.
- **Un role par appareil.** Ambilight, couleur fixe, effets seulement, ou eteint. Luminosite et nom pour chacun.
- **Notifications.** Discord, WhatsApp ou l'appli de ton choix : une respiration douce dans sa couleur, sans flash blanc.
- **Effets en JSON.** Un fichier simple dans `%APPDATA%\Lueur\effets`, lance par un clic ou par une requete locale.
- **Mises a jour depuis l'appli.** Lueur verifie GitHub, telecharge, controle l'empreinte SHA-256 et s'installe tout seul.

## Installer

1. Telecharge `Lueur-Setup-x.y.z.exe` dans [Releases](https://github.com/aymanmechal/Lueur/releases/latest).
2. Lance-le. Pas besoin de droits administrateur : Lueur s'installe dans ton profil.
3. Lueur s'ouvre, trouve tes appareils et se lance avec Windows (decochable dans Reglages).

Windows 10 ou 11, 64 bits. OpenRGB est livre dedans, rien d'autre a installer.
Pour la RAM, la carte mere et la carte graphique, va dans **Reglages > Composants du PC** :
Lueur installe le pilote PawnIO (une fenetre Windows te demande ton accord).

Verifier l'installateur : `Get-FileHash Lueur-Setup-x.y.z.exe` doit donner la meme empreinte que `SHA256SUMS.txt`.

## Ce que ca consomme

| Profil | Lecture de l'ecran et calcul | Images par seconde |
|---|---|---|
| Leger | ~0,08 % du processeur | 20 |
| Equilibre | ~0,09 % | 30 |
| Cine | ~0,13 % | 60 |

Mesure au banc d'essai (`cargo test --release -- --ignored --nocapture cout`) sur un Ryzen 5 5600X et une RX 590, image
1080p, 2 bandes de 54 LED. L'envoi aux appareils s'y ajoute (~0,04 %). Le moteur occupe environ 30 Mo de memoire.

Les appareils sans fil sont limites a 20 images par seconde pour ne pas vider leur batterie.

## Vie privee

Aucune telemetrie, aucun compte, aucune pub. L'appli ne parle qu'a ton PC (`127.0.0.1`) et a GitHub pour les
mises a jour (desactivable). Details dans [SECURITY.md](SECURITY.md).

## Pour ton IA

Tout se pilote par une petite API locale : `http://127.0.0.1:6743`. Un effet, c'est un JSON avec des calques
(couleur, vague, respiration, remplissage, etincelles...). La doc complete, faite pour etre lue par une IA,
est dans [docs/API-LEDS.md](docs/API-LEDS.md) et dans l'onglet **Pour ton IA** de l'appli.

```powershell
Invoke-RestMethod -Method Post http://127.0.0.1:6743/play -Body '{"name":"vague"}'
```

## Construire depuis le code

Il faut [Rust](https://rustup.rs) et Inno Setup 6. Le script telecharge le reste.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build.ps1      # exe et installateur dans dist/
powershell -ExecutionPolicy Bypass -File scripts/verifier.ps1   # tests
```

## Licence

GPL-3.0-or-later, voir [LICENSE](LICENSE). Composants tiers (dont OpenRGB, GPL-2.0) : [NOTICE.md](NOTICE.md).

## In English

Lueur drives your PC lighting (LED strips, mouse, keyboard, controller, RAM, motherboard, GPU) through OpenRGB,
with a desk map so ambilight follows where each device really sits. Low CPU, no telemetry, local API for scripts
and AI agents, self-updating from GitHub Releases. Windows 10/11 x64. The app itself is in French.
