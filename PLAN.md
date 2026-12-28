# Refonte et remise a niveau (28/12/2026)

Ayman a donne carte blanche pour toute la refonte, changement de langage compris. L'avancement est dans `CURRENT.md`.

## But

Une appli qui ne pese rien pendant un jeu, un ambilight plus juste, et un projet facile a reprendre.

## Ce qui ne change pas

- L'API locale (adresses, noms, reponses) : AyBar, les mods et les raccourcis continuent de marcher.
- Les reglages, effets et appareils deja enregistres. OpenRGB 1.1, livre tel quel. Le nom et la DA.

## Etapes

| Etape | Verification | Etat |
| --- | --- | --- |
| Copie du projet et des reglages (`Lueur-copie-2026-12-28`) | fichiers presents | fait |
| Moteur en Rust | tests, faux serveur OpenRGB | fait |
| Ambilight : reduction par la carte graphique, calcul en lumiere, lissage, bandes noires, ecran source | tests, comparaison avant / apres sur images | fait |
| Ampoules WiZ : LED blanches | tests des commandes | fait, a voir en vrai |
| Interface refaite, un fichier par page | captures de 420 a 1920 px, clair et sombre | fait |
| Menage : Python retire, scripts, CI, docs, AGENTS.md | `scripts/verifier.ps1` | fait |
| Installation sur le PC | voir `CURRENT.md` | voir `CURRENT.md` |
| Publication sur GitHub | version 2.0.0 dans Releases, empreinte verifiee | fait |

## Laisse de cote

- Ecrans HDR : Windows donne une image convertie, l'ambilight marche mais sans les tres hautes lumieres.
- Remplacer OpenRGB : il gere trop d'appareils pour le refaire.
