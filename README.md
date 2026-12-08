<img src="ui/logo.svg" width="64" alt="">

# Lueur

Lueur pilote les LED de ton PC depuis une seule petite appli : bandes derriere l'ecran (ambilight),
souris, clavier, manette, RAM, carte mere, carte graphique, tout ce qu'OpenRGB sait gerer.
Tu places chaque appareil sur un plan de ton bureau, et l'ambilight et les effets suivent leur vraie position.
Fait par Ayman.

[Installer](#installer) - [Ce que ca consomme](#ce-que-ca-consomme) - [Vie privee](#vie-privee) - [Pour ton IA](#pour-ton-ia) - [In English](#in-english)

## Ce que tu as

- **Trois ambiances.** *Leger* (couleur douce, presque rien en processeur), *Equilibre*, et *Cine* qui
  lit l'image a fond pour les films et les series. Lueur passe en Cine tout seul quand une video est en plein ecran.
- **Le plan de ton bureau.** Glisse tes ecrans, ta tour, ton clavier, ta souris : l'ambilight prend la couleur
  du bord d'ecran le plus proche de chaque appareil.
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

| Ambiance | Processeur (Ryzen 5 5600X) | Mesure |
|---|---|---|
| Leger | ~0,8 % | 2 bandes de 54 LED, ecran 1080p |
| Equilibre | ~1,0 % | idem |
| Cine | ~2,8 % | idem, video plein ecran |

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

## Lancer depuis le code

```powershell
pip install -r requirements.txt
pythonw lueur_main.pyw            # fenetre
pythonw lueur_main.pyw --background   # moteur + icone pres de l'horloge
powershell -File scripts/build.ps1    # installateur dans dist/
```

## Licence

GPL-3.0-or-later, voir [LICENSE](LICENSE). Composants tiers (dont OpenRGB, GPL-2.0) : [NOTICE.md](NOTICE.md).

## In English

Lueur drives your PC lighting (LED strips, mouse, keyboard, controller, RAM, motherboard, GPU) through OpenRGB,
with a desk map so ambilight follows where each device really sits. Low CPU, no telemetry, local API for scripts
and AI agents, self-updating from GitHub Releases. Windows 10/11 x64. The app itself is in French.
