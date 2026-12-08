# Travailler sur Lueur (pour une IA ou un dev)

Lis d'abord `docs/ARCHITECTURE.md` (comment c'est construit) et `docs/API-LEDS.md` (l'API locale).

## Regles

- **Leger avant tout.** Le moteur tourne en permanence, souvent pendant un jeu ou un partage d'ecran Discord :
  vise moins de 1 % de processeur en profil Leger. Mesure avant et apres tout changement dans la boucle.
- **Interface en francais**, tutoiement, boutons qui disent leur action, pas d'emoji. DA « Ay » : fond peche
  `#FBE2D3`, corail `#FF6B45`, jamais de texte blanc sur le corail, Bricolage Grotesque + Instrument Sans,
  icones Phosphor (`ui/icons.json`). Pas de flash blanc dans les effets de notification.
- **Pas de telemetrie.** Seule connexion sortante : l'API GitHub Releases pour les mises a jour.
- **OpenRGB** n'est pas thread-safe : passe par `Hub.pending` depuis l'API.
- Chaque fichier source commence par `# SPDX-License-Identifier: GPL-3.0-or-later`.
- Un nouveau composant tiers livre = une ligne dans `NOTICE.md`.

## Commandes

```powershell
pip install -r requirements.txt
pythonw lueur_main.pyw --background     # moteur (API sur http://127.0.0.1:6743)
pythonw lueur_main.pyw                  # fenetre
python -m pyflakes lueur lueur_main.pyw # doit etre propre
powershell -File scripts/build.ps1      # installateur dans dist/
```

Pour tester la version installee par-dessus elle-meme :
`dist\Lueur-Setup-x.y.z.exe /VERYSILENT /SUPPRESSMSGBOXES /UPDATE` (Lueur s'arrete puis se relance en fond).

## Publier une version

1. `VERSION` dans `lueur/__init__.py`.
2. `docs/changelog/x.y.z.md` (texte affiche dans Releases et dans l'appli).
3. `git tag vx.y.z && git push --tags` : GitHub Actions fait le reste.
