# Securite

## Signaler une faille

Ouvre un rapport prive depuis l'onglet **Security > Report a vulnerability** du depot GitHub
`aymanmechal/Lueur`. Ne publie pas le detail d'une faille dans une issue publique.

Reponse visee : sous 7 jours. Seule la derniere version publiee recoit des correctifs.

## Ce que fait Lueur sur ton PC

- **Reseau local uniquement.** L'API ecoute sur `127.0.0.1:6743` (HTTP) et `127.0.0.1:6744` (UDP).
  Les requetes venant d'une page web sont refusees (controle `Origin` et `Sec-Fetch-Site`), les actions
  qui changent quelque chose sont en POST, et un corps de requete est limite a 1 Mo.
- **Une seule connexion Internet :** la verification des mises a jour sur l'API GitHub Releases
  (desactivable dans Reglages). Aucune telemetrie, aucun compte, aucune publicite.
- **Mises a jour verifiees :** l'installateur telecharge est controle par SHA-256 (empreinte GitHub ou
  fichier `SHA256SUMS`) avant d'etre lance.
- **Droits administrateur :** jamais par defaut. Ils ne sont demandes (fenetre Windows UAC) que si tu
  actives la detection de la carte mere, de la RAM et de la carte graphique, qui a besoin du pilote PawnIO
  et d'OpenRGB en administrateur.
- **Donnees :** reglages, effets et journal dans `%APPDATA%\Lueur`. Rien d'autre n'est ecrit.
