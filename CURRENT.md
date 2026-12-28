# Ou on en est

Mis a jour le 28/12/2026. Moins de 80 lignes : retire ce qui est termine.

Lueur 2.0.0 (Rust) est construit et installe sur le PC d'Ayman. Rien n'est pousse sur GitHub : la derniere version publiee
est la 1.4.1.

**Prochaine action** : Ayman regarde l'ambilight et l'ampoule en vrai, puis dit s'il veut publier.

## A verifier par Ayman (la refonte a ete faite ecran eteint, LED eteintes)

- [ ] L'ambilight sur le vrai ecran : l'image apparait dans Ambiance et les bandes la suivent.
- [ ] L'ampoule en blanc : Couleur, premier carre. Elle doit etre plus forte, sans violet. « Teinte du blanc » la rechauffe.
- [ ] Une couleur pale sur l'ampoule (rose clair, bleu clair) : le dosage du blanc ajoute se regle dans `devices/wiz.rs`.
- [ ] Avec deux ecrans : le choix de l'ecran source.

## Pour publier (avec son accord)

`git push origin HEAD:main`, attendre la verification verte, puis `git tag v2.0.0` et `git push --tags`.
`release.yml` et `verification.yml` sont nouveaux : jamais lances sur GitHub.

## Revenir a la 1.5.1

Lancer `Lueur-copie-2026-12-28\Lueur-Setup-1.5.1.exe`. Les reglages d'avant sont a cote, dans `reglages-1.5.1`.

## Idees notees en route

- Eteindre les LED quand Windows met l'ecran en veille : aujourd'hui elles gardent la derniere image.
- Ecrans HDR : lire l'image en 16 bits.

## Etat de reference

| Action | 1.5.1 | 2.0.0 |
| --- | --- | --- |
| Appareils d'OpenRGB trouves (2 bandes, manette) et ampoule | marche | marche, vrai materiel |
| Reglages, favoris, notifications repris | - | marche, vrai config.json |
| Couleur, luminosite, roles, effets, UDP, tout eteindre | marche | marche, faux serveur |
| Veille et reveil, OpenRGB coupe puis relance | marche | marche, faux serveur |
| Commandes de l'ampoule (blanc, teinte, renvoi, rythme) | blanc en RVB | marche, fausse ampoule |
| Fenetre : ouverture, une seule a la fois, onglets | marche | marche, version installee |
| Processeur, LED eteintes | 0,04 % | 0,00 % |
| Processeur, ambilight | 2,7 % (affiche par l'appli) | ~0,1 % au banc d'essai, a relever en vrai |
| Taille installee | 126 Mo | 57 Mo, dont 49 pour OpenRGB |
