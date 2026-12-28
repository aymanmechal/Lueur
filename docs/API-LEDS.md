# Lueur : piloter les LED (guide pour IA)

Lueur est un petit serveur local qui pilote **tous les appareils RGB vus par OpenRGB** : bandes LED autour de l'écran, souris, clavier, manette, RAM, ventilateurs…
Tout passe par HTTP sur **`http://127.0.0.1:6743`** (et UDP `127.0.0.1:6744` pour le temps réel).
Aucune dépendance à installer côté projet : un simple appel HTTP suffit.
Code source : https://github.com/aymanmechal/Lueur (effets : `src/effects.rs`, routes : `src/api.rs`).

**Tu fais un mod de jeu ?** Va directement à la partie 4 : effets prêts à copier (charge de ki, transformation, rayon) et classe Java compatible Java 8.

## Les appareils en 30 secondes

- `GET /layout` donne la liste : pour chaque appareil, sa `key` (identifiant stable), son `type` (`ledstrip`, `mouse`, `keyboard`, `gamepad`, `dram`, `motherboard`, `gpu`, `cooler`, `case`…), son `alias` (nom choisi par l'utilisateur, ex. `exterieure`), son nombre de LED `n` et sa position sur le plan.
- Pour viser un appareil dans un effet ou une frame : `"device": "souris"` (un type, en français ou en anglais), `"device": "exterieure"` (un alias), une `key`, ou une liste `["souris", "clavier"]`. Par défaut : `all`.
- Types en français acceptés : `bande`, `souris`, `clavier`, `manette`, `casque`, `tapis`, `ram`, `carte-mere`, `carte-graphique`, `ventilateur`, `boitier` / `tour`, `lumiere`, `enceinte`.
- Les **bandes autour d'un écran** ont un ordre : chez Ayman, LED 0 = en bas à gauche, puis gauche (14, bas → haut), haut (26, gauche → droite), droite (14, haut → bas). Deux bandes de 54 LED placées : `exterieure` et `interieure`. OpenRGB peut annoncer un `n` plus grand que le nombre de LED placées (somme de `place.segments`) : ne code jamais un nombre de LED en dur.
- Les appareils sont placés sur un plan (vu de face, autour des écrans). Les axes des effets (`x`, `y`, `around`…) suivent ce plan : une vague `axis: "x"` traverse la souris, le clavier et les bandes de gauche à droite.
- Couleurs : `"#ff6a00"`, `"ff6a00"`, `"f60"`, `[255,106,0]` ou un nom (`rouge`, `bleu`, `vert`, `jaune`, `orange`, `violet`, `rose`, `blanc`, `cyan`, `or`, `noir`, ou les noms anglais).

## Trois façons de piloter

| Besoin | Moyen | Exemple |
|---|---|---|
| Animation toute faite (attaque, alerte, aura…) | **Effet JSON** enregistré puis lancé par son nom | `GET /play?name=kamehameha` |
| Animation unique, générée à la volée | **Effet JSON** envoyé directement | `POST /play` + JSON |
| Contrôle total LED par LED, suivi d'une valeur du jeu | **Frame** (HTTP) ou **UDP** à 60 i/s | `POST /frame`, paquet UDP |

**Recommandé pour un mod de jeu :** créer un fichier d'effet par action du jeu (dans `effets/`), puis appeler `/play?name=...` quand l'action arrive. Lueur gère l'animation, le retour à l'ambiance et les priorités : le jeu n'envoie qu'une requête.

---

## 1. Les effets JSON

### Où les mettre
- Dossier : `%APPDATA%\Lueur\effets\` → un fichier `<nom>.json` par effet. Le nom de fichier = le nom à appeler. Pris en compte tout de suite, sans redémarrage.
- Ou par l'API : `POST /effects/save` avec l'effet en JSON (il est vérifié avant d'être écrit).

### Structure

```json
{
  "name": "kamehameha",
  "label": "Kamehameha",
  "description": "Charge bleue, éclair blanc, puis rayon.",
  "vars": { "color": "3aa0ff" },
  "base": "black",
  "priority": 5,
  "loop": false,
  "fade_in": 0,
  "fade_out": 300,
  "steps": [
    { "ms": 1500, "layers": [
        { "type": "charge", "color": "$color", "from": 0.05, "to": 1, "ease": "in", "flicker": 0.2 },
        { "type": "fill", "color": "#ffffff", "axis": "up", "opacity": 0.4, "blend": "add" }
    ]},
    { "ms": 150, "type": "solid", "color": "white" },
    { "ms": 1800, "type": "wave", "colors": ["$color", "#002040"], "axis": "x", "speed": 2, "width": 0.35 },
    { "ms": 700, "type": "fade", "color": "$color", "ease": "out" }
  ]
}
```

| Champ | Défaut | Rôle |
|---|---|---|
| `steps` | **obligatoire** | Étapes jouées l'une après l'autre. |
| `steps[].ms` | 0 | Durée de l'étape. **0 = infinie** (l'effet tourne jusqu'à `/stop`). |
| `steps[].layers` | – | Calques superposés dans l'ordre. Raccourci : mettre directement `type`, `color`… dans l'étape = 1 seul calque. |
| `vars` | `{}` | Variables par défaut. Toute valeur `"$nom"` est remplacée. On les change à l'appel : `/play?name=x&color=ff0000`. |
| `base` | `scene` | Ce qu'il y a sous les calques : `scene` (l'ambiance en cours), `black` (noir), `dim` (ambiance assombrie). `black` et `dim` ne touchent que les appareils visés. |
| `full` | false | `true` = l'effet est à 100 % de luminosité, quels que soient la luminosité générale et celle de chaque appareil. L'ambiance en dessous garde la sienne. Pour un moment fort (attaque, transformation), pas pour un effet permanent. |
| `device` | `all` | Appareil(s) visé(s) par tout l'effet (voir plus bas). |
| `priority` | 0 | Un effet ne remplace pas un effet **plus prioritaire** sur le même canal (sauf `force=1`). Les canaux se superposent par priorité croissante. Les notifications sont à -10 (respiration faible → fort de la couleur de l'appli, sur fond noir). |
| `channel` | `main` | Canal par défaut de l'effet (remplacé par `channel` dans la requête). |
| `loop` | false | `true` = en boucle, ou un nombre de répétitions. |
| `fade_in` / `fade_out` | 0 | Fondu d'entrée et de sortie (ms). `fade_out` s'applique aussi sur `/stop`. |
| `label`, `description` | – | Affichés dans l'app Lueur. |

### Les calques (`type`)

Champs communs à tous les calques :

| Champ | Défaut | Rôle |
|---|---|---|
| `color` / `colors` | blanc | Une couleur, ou une liste pour les calques qui en mélangent plusieurs. |
| `device` | `all` | Appareil(s) visé(s) : type (`souris`, `clavier`, `bande`…), alias, `key`, ou liste. Aussi possible au niveau de l'effet entier. |
| `zone` | `all` | `all`, `left`, `top`, `right`, `bottom`, `sides`, combinaisons `left+top`, ou plage d'index `[10, 20]` (index dans chaque appareil). Pour un appareil posé sur le plan, sa zone est le côté d'écran le plus proche. |
| `strip` | `both` | Ancien nom : `both`, `outer` (1re bande d'écran), `inner` (2e). Préfère `device`. |
| `opacity` | 1 | 0 à 1. |
| `blend` | `normal` | `normal` (recouvre), `add` (ajoute de la lumière), `multiply` (teinte). |
| `axis` | selon le type | Direction : `around` (autour de l'écran : bas gauche → haut → bas droite), `up` (des deux bas vers le haut milieu), `x` (gauche → droite sur le plan), `y` (bas → haut sur le plan), `center` (milieu → bords). |
| `reverse` | false | Inverse l'axe. |
| `ease` | `linear` | `linear`, `in`, `out`, `inout` (pour `charge`, `fade`, `fill`). |
| `duration` | durée de l'étape | Durée de la progression (ms) quand l'étape est infinie. |

| Type | Ce que ça fait | Paramètres propres |
|---|---|---|
| `solid` | Couleur pleine. | – |
| `pulse` | Respiration. | `period` (ms, 1000), `min` (0.15). Avec `colors` : passe d'une couleur à l'autre. |
| `charge` | Montée en puissance avec scintillement. | `from` (0.05), `to` (1), `flicker` (0.15). |
| `fade` | Fondu de l'intensité. | `from` (1), `to` (0). |
| `strobe` | Clignotement. | `period` (ms, 120), `min` (intensité de la phase basse, 0). Conseil : `min` 0.15 et `base` `black`, c'est plus doux pour les yeux. |
| `wave` | Une bande lumineuse qui se déplace. | `speed` (passages/s, 1), `width` (0.25), `sharpness` (1). Avec 2 `colors` : tête puis fond. |
| `chase` | Comètes qui tournent. | `speed` (tours/s, 0.5), `count` (1), `tail` (0.15). |
| `gradient` | Dégradé de `colors` le long de l'axe. | `speed` (défilement, 0), `spread` (1), `wrap` (true). |
| `rainbow` | Arc-en-ciel. | `speed` (0.2), `spread` (1). |
| `sparkle` | Étincelles aléatoires. | `density` (0.15), `rate` (par seconde, 12). Avec `colors` : couleur au hasard. |
| `fill` | Jauge qui se remplit le long de l'axe (par défaut `up`). | `from` (0), `to` (1), `soft` (0.06). Avec `colors` : dégradé le long de la jauge. |
| `fire` | Flammes. | `speed` (1). Couleurs par défaut rouge, orange, jaune. |

### Lancer, arrêter, gérer

| Requête | Rôle |
|---|---|
| `GET /play?name=NOM[&color=...&autre_var=...][&channel=C][&force=1]` | Lance un effet enregistré. Les paramètres en plus remplacent les `vars`. |
| `POST /play` (corps = l'effet JSON, ou `{"effect": {...}, "vars": {...}, "channel": "..."}`) | Lance un effet sans l'enregistrer. |
| `GET /stop[?channel=C]` | Arrête tous les effets, ou un seul canal (avec son `fade_out`). |
| `GET /effects` | Liste des effets enregistrés. |
| `GET /effects/get?name=NOM` | Contenu d'un effet. |
| `POST /effects/save` (corps = effet avec `name`) | Vérifie puis enregistre. |
| `POST /effects/delete` `{"name": "NOM"}` | Supprime. |

**Canaux :** par défaut un effet joue sur le canal `main`, et un nouvel effet y remplace l'ancien. Pour superposer (par exemple une aura en continu et un flash quand on prend un coup), utilise des canaux différents : `/play?name=aura&channel=aura` puis `/play?name=coup&channel=hit`.

Réponse : `200` + l'état, `409` si un effet plus prioritaire joue déjà sur ce canal, `400` + `{"error": "message clair"}` si l'effet est invalide.

---

## 2. Contrôle direct

### HTTP `POST /frame`
Affiche une image fixe pendant `ms` millisecondes (1000 par défaut), puis l'ambiance revient. Pour animer, renvoie une image avant la fin. Seuls les appareils cités changent.

```json
{ "colors": ["#ff0000", "#ff2000", "..."], "ms": 500 }
{ "colors": [[...54 couleurs bande ext...], [...54 couleurs bande int...]] }
{ "devices": { "souris": "red", "clavier": ["#ff0000", "#00ff00", "..."] }, "ms": 300 }
{ "zones": { "left": "red", "top": "#00ff00", "right": "blue" }, "ms": 2000 }
{ "color": "violet", "device": "manette", "ms": 300 }
```

- `colors` en liste simple : la même suite sur chaque bande d'écran.
- `colors` en liste de listes : une liste par bande d'écran, dans l'ordre.
- `devices` : une couleur ou une liste de couleurs par appareil.

### UDP `127.0.0.1:6744` (temps réel, 60 i/s et plus)
Paquet = l'octet `L` (0x4C) suivi de RGB, au choix :
- **LED placées sur la première bande d'écran × 3 octets** (somme de `place.segments` dans `/layout`, ici 54) → même image sur toutes les bandes d'écran ;
- **le double** (ici 108 × 3 octets) → bande extérieure puis bande intérieure ;
- **toutes les LED × 3 octets** (`leds` dans `/status`) → tout, dans l'ordre de `/layout` (`offset` de chaque appareil).

L'image reste affichée 500 ms après le dernier paquet, puis l'ambiance revient. Les effets JSON passent par-dessus.

## 3. Le reste de l'API (ambiance)

| Requête | Rôle |
|---|---|
| `GET /status` | État complet : mode, profil, luminosité, effets en cours, processeur… |
| `GET /mode?name=ambilight\|static\|off\|manual` | Source : écran, couleur fixe, éteint, ou `manual` (rien sauf effets / frames). |
| `GET /profile?name=leger\|equilibre\|cine` | Profil de l'ambiance écran. |
| `GET /auto?on=1\|0` | Passage auto en Ciné quand une vidéo est en plein écran. |
| `GET /source?name=pc\|tiktok` | Lecture de l'écran : tout l'écran (`pc`) ou seulement le cadre de la vidéo (`tiktok`). |
| `GET /screen?id=auto\|ID` | Écran source : `auto` (chaque appareil lit l'écran où il est posé) ou l'`id` d'un écran de `/layout` (tous les appareils lisent celui-là). S'il est débranché, `screen_missing` vaut `true` dans `/status` et Lueur revient à `auto` en attendant. |
| `GET /set?profile=NOM&saturation=1.9&smoothing=0.38&gamma=2.1&depth=0.13&fps=30` | Règle un profil. `black_threshold` (0 à 80) vaut pour tous les profils. `GET /reset_profile?name=NOM` remet les réglages d'origine. |
| `POST /capture/image` `{"since": 12}` | Dernière image lue à l'écran, réduite, en octets : largeur et hauteur (2 octets chacune, petit-boutiste), numéro (4 octets), puis rouge, vert, bleu de chaque pixel. `204` si `since` est déjà ce numéro. |
| `POST /tiktok/zone` `{"zone": [g, h, d, b]}` | Cadre de la vidéo en fractions de l'écran (0 à 1). `POST /tiktok/detect` le trouve tout seul. |
| `POST /theme` `{"name": "auto"}` | Thème de la fenêtre : `auto` (Windows), `aybar`, `light`, `dark`. |
| `POST /settings` `{"power_off": true}` | Éteindre les LED à l'arrêt et à la mise en veille du PC (appareils cochés avec `off_with_pc`). |
| `GET /color?hex=ff6a00` | Couleur fixe (passe en mode couleur, sauf avec `keep_mode=1`). |
| `GET /brightness?v=0..100` | Luminosité générale (s'applique aussi aux effets, sauf ceux avec `"full": true`). |
| `GET /toggle` | Allumer / éteindre. |
| `GET /flash?hex=ff0000&times=3&ms=150` | Flash rapide (faible → fort, sur fond noir). |
| `GET /hold?hex=..&anim=solid\|pulse\|charge&ms=0` | Couleur tenue (ms=0 : jusqu'à `/clear`). |
| `GET /clear` | Coupe tous les effets et frames. |
| `GET /preview` | Couleurs envoyées : `colors` (toutes les LED, 6 caractères hex chacune), `outer`, `inner` (bandes d'écran). |
| `GET /layout` | Écrans, appareils (key, type, alias, n, offset, rôle, placement, positions des LED). `connected: false` : appareil déjà vu mais absent (`n` vaut 0), ou ampoule qui ne répond plus. |
| `GET /device/identify?key=...` | Fait respirer un appareil en corail pour le reconnaître. `&white=1` : blanc fixe 4 s (pour comparer les blancs). |
| `GET /devices/rescan` | Cherche les appareils branchés depuis. |
| `GET /notif/from?app=..&label=..&color=..` | Pour une app qui montre des notifications pour d'autres (AyBar) : la notification Windows qu'elle montre maintenant vient de `app`. Elle respire avec la règle de `app`, sinon avec `color` et le rythme de la règle de l'app qui l'a montrée. `app` et `label` apparaissent dans « Ajouter une appli ». |
| `POST /devices/all` `{"on": true}` | Allume ou éteint tous les appareils. |
| `POST /device/forget` | `{"key": "..."}` : oublie un appareil absent (ses réglages sont effacés). |
| `POST /device/set` | `{"key": "...", "role": "sync\|color\|effects\|off", "alias": "...", "color": "...", "brightness": 0-100, "place": {...}, "off_with_pc": true, "on": true, "hours": {"from": "20:00", "to": "07:00"}, "notifs_when_off": true, "warmth": 0, "speed": "normal"}`. `warmth` : teinte du blanc, de -100 (plus froid) à 100 (plus chaud) ; les couleurs vives ne changent pas. Sur une ampoule WiZ : de 6500 K (0) à 2700 K (100). `speed` : réactivité à l'écran, `doux`, `normal` ou `vif`. `on` : interrupteur. `hours` (ou `null`) : allumé seulement à ces heures. `notifs_when_off` : éteint, il s'allume quand même pour les notifications et les effets. `/layout` donne aussi `dark_now`. |
| `POST /wiz/find` | Cherche les ampoules WiZ du réseau local : `{"bulbs": [{"mac", "ip", "added"}]}`. |
| `POST /wiz/add` | `{"mac": "...", "ip": "..."}` (après une recherche) ou `{"ip": "192.168.1.20"}` seul. Renvoie `locked: true` si l'ampoule refuse les commandes (« Autoriser tous les contrôles » dans l'appli WiZ). |
| `POST /wiz/remove` | `{"key": "light\|WiZ\|<mac>"}` |
| `POST /favorites` | `{"add": "ff6b45"}` ou `{"remove": "ff6b45"}` : couleurs favorites (dans `/status`, `favorite_colors`). |

**Rôles d'un appareil :** `sync` (suit l'ambiance), `color` (garde sa couleur), `effects` (noir, sauf effets), `off` (Lueur n'y touche pas, même pour les effets).

Les requêtes acceptent les paramètres en URL **ou** en corps JSON (POST).

---

## 4. Mod de jeu (Minecraft et autres)

### Règles
- **Côté client seulement.** `127.0.0.1` est le PC du joueur. Si l'événement naît sur le serveur, envoie un paquet au client, qui appelle Lueur. Ne charge pas cette classe sur un serveur dédié.
- **Au changement d'état, pas à chaque tick.** Une requête quand la charge commence, une quand elle s'arrête.
- **Mets les effets dans le mod** et envoie-les avec `POST /play` : rien à installer dans `effets/`, et ça marche chez tous les joueurs qui ont Lueur.
- **Garde `device` à `all`** (ne le mets pas). Viser un appareil que le joueur n'a pas renvoie une erreur `400`.
- **Arrête les effets sans fin** (`ms: 0`) quand l'action s'arrête, à la mort, à la déconnexion et à la fermeture du jeu. Sinon ils restent allumés.
- **Ampoules WiZ** : un blanc (`ffffff`, `ffd9a8`) allume leurs LED blanches, bien plus fortes que les couleurs. 4 couleurs par seconde au plus, et jusqu'à 1,2 s de retard. Elles suivent une charge ou une aura, mais peuvent rater un flash court.
- Prévois une option pour couper l'intégration, et une pour adoucir les flashs (joueurs photosensibles).

### Qui fait quoi

| Moment du jeu | Requête | Canal | Priorité |
|---|---|---|---|
| Le joueur commence à charger son ki | `play` ki-charge | `ki` | 5 |
| Il arrête de charger | `stop` | `ki` | |
| Il se transforme | `stop` `ki`, `play` transformation, puis `play` aura | `action`, `aura` | 10, 0 |
| Il quitte sa forme | `stop` | `aura` | |
| Il prépare un kamehameha (touche tenue) | `play` kamehameha-charge | `action` | 10 |
| Il tire | `play` kamehameha-tir (remplace la charge) | `action` | 10 |
| Il annule l'attaque | `stop` | `action` | |
| Il prend un coup | `play` coup | `coup` | 20 |
| Mort, déconnexion, fermeture | `stop` sur `ki`, `aura`, `action`, `coup` | | |

Les canaux se superposent : l'aura continue sous l'attaque et réapparaît quand l'attaque est finie.

### Les effets, prêts à copier
Change la couleur sans toucher au fichier avec `vars` : `{"effect": {...}, "vars": {"color": "ffd000"}}`.
Exemples : ki bleu `3aa0ff`, doré `ffd000`, rouge `ff2020`, violet `9b30ff`, vert `00ff40`.

**ki-charge** : monte en 3 secondes, puis reste haut jusqu'au `stop`.
```json
{ "name": "ki-charge", "channel": "ki", "priority": 5, "base": "dim", "fade_in": 150, "fade_out": 400,
  "vars": { "color": "3aa0ff" },
  "steps": [ { "ms": 0, "layers": [
    { "type": "charge", "color": "$color", "from": 0.1, "to": 0.85, "duration": 3000, "ease": "in", "flicker": 0.25 },
    { "type": "wave", "color": "$color", "axis": "up", "speed": 1.4, "width": 0.25, "blend": "add", "opacity": 0.5 },
    { "type": "sparkle", "color": "ffffff", "density": 0.08, "rate": 14, "blend": "add", "opacity": 0.5 } ] } ] }
```

**transformation** : montée, éclat, flammes de la couleur de la forme.
```json
{ "name": "transformation", "channel": "action", "priority": 10, "base": "black", "fade_out": 600,
  "vars": { "color": "ffd000" },
  "steps": [
    { "ms": 1200, "type": "charge", "color": "$color", "from": 0.05, "to": 1, "ease": "in", "flicker": 0.35 },
    { "ms": 180, "type": "solid", "color": "ffffff" },
    { "ms": 1800, "layers": [
      { "type": "fire", "colors": ["$color", "$color", "ffffff"], "speed": 1.6 },
      { "type": "sparkle", "color": "ffffff", "density": 0.12, "blend": "add", "opacity": 0.6 } ] } ] }
```

**aura** : tourne en fond tant que la forme est active.
```json
{ "name": "aura", "channel": "aura", "priority": 0, "base": "dim", "fade_in": 500, "fade_out": 800,
  "vars": { "color": "ffd000" },
  "steps": [ { "ms": 0, "layers": [
    { "type": "pulse", "color": "$color", "period": 1600, "min": 0.35, "opacity": 0.8 },
    { "type": "sparkle", "color": "$color", "density": 0.06, "rate": 8, "blend": "add", "opacity": 0.6 } ] } ] }
```

**kamehameha-charge** : l'énergie se resserre, jusqu'au tir ou au `stop`.
```json
{ "name": "kamehameha-charge", "channel": "action", "priority": 10, "base": "black", "fade_in": 100, "fade_out": 300,
  "vars": { "color": "3aa0ff" },
  "steps": [ { "ms": 0, "layers": [
    { "type": "charge", "color": "$color", "from": 0.05, "to": 0.7, "duration": 2500, "ease": "in", "flicker": 0.2 },
    { "type": "wave", "color": "ffffff", "axis": "center", "reverse": true, "speed": 1.8, "width": 0.2, "blend": "add", "opacity": 0.45 } ] } ] }
```

**kamehameha-tir** : éclat, puis le rayon traverse les LED. Règle la durée du rayon avec `ms` dans `vars`.
```json
{ "name": "kamehameha-tir", "channel": "action", "priority": 10, "base": "black", "fade_out": 500,
  "vars": { "color": "3aa0ff", "ms": 1800 },
  "steps": [
    { "ms": 150, "type": "solid", "color": "ffffff" },
    { "ms": "$ms", "layers": [
      { "type": "solid", "color": "$color", "opacity": 0.55 },
      { "type": "wave", "color": "ffffff", "axis": "x", "speed": 3, "width": 0.3, "blend": "add", "opacity": 0.8 } ] },
    { "ms": 600, "type": "fade", "color": "$color", "ease": "out" } ] }
```

**coup** : rouge bref par-dessus le reste.
```json
{ "name": "coup", "channel": "coup", "priority": 20, "base": "scene",
  "vars": { "color": "ff1010" },
  "steps": [ { "ms": 350, "type": "fade", "color": "$color", "from": 0.9, "to": 0, "ease": "out" } ] }
```

**jauge** : un niveau de 0 à 1 (ki, vie). Relance-la seulement quand la valeur change, 10 fois par seconde au plus.
```json
{ "name": "jauge", "channel": "ki", "priority": 5, "base": "black", "fade_out": 400,
  "vars": { "color": "3aa0ff", "v": 0.5 },
  "steps": [ { "ms": 0, "type": "fill", "color": "$color", "axis": "up", "from": "$v", "to": "$v" } ] }
```

### Java (Java 8 et plus, sans bibliothèque)

Un seul fil envoie tout, dans l'ordre : un `stop` ne peut pas doubler le `play` qui le précède. Le jeu n'attend jamais, et rien ne plante si Lueur est fermé.

```java
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;

public final class Lueur {
    private static final String BASE = "http://127.0.0.1:6743";
    private static final ThreadPoolExecutor FIL = new ThreadPoolExecutor(1, 1, 0, TimeUnit.SECONDS,
            new ArrayBlockingQueue<Runnable>(32), r -> {
                Thread t = new Thread(r, "Lueur");
                t.setDaemon(true);
                return t;
            }, new ThreadPoolExecutor.DiscardOldestPolicy());

    private Lueur() { }

    /** effet = le JSON d'un effet, couleur = "ffd000". */
    public static void play(String effet, String couleur) {
        envoyer("/play", "{\"effect\":" + effet + ",\"vars\":{\"color\":\"" + couleur + "\"}}");
    }

    public static void stop(String canal) {
        envoyer("/stop", "{\"channel\":\"" + canal + "\"}");
    }

    /** Mort, déconnexion, sortie du monde. */
    public static void stopTout() {
        for (String c : new String[] {"ki", "aura", "action", "coup"}) stop(c);
    }

    private static void envoyer(String route, String json) {
        FIL.execute(() -> {
            try {
                HttpURLConnection c = (HttpURLConnection) new URL(BASE + route).openConnection();
                c.setConnectTimeout(300);
                c.setReadTimeout(1000);
                c.setRequestMethod("POST");
                c.setRequestProperty("Content-Type", "application/json");
                c.setDoOutput(true);
                try (OutputStream o = c.getOutputStream()) { o.write(json.getBytes(StandardCharsets.UTF_8)); }
                int code = c.getResponseCode();   // 409 : un effet plus prioritaire joue déjà, c'est normal
                try (InputStream i = code < 400 ? c.getInputStream() : c.getErrorStream()) {
                    if (code == 400 && i != null) {
                        java.util.Scanner s = new java.util.Scanner(i, "UTF-8").useDelimiter("\\A");
                        System.err.println("[Lueur] effet refusé : " + (s.hasNext() ? s.next() : ""));
                    }
                }
            } catch (Exception ignored) {
                // Lueur n'est pas lancé
            }
        });
    }
}
```

Exemple : `Lueur.play(KI_CHARGE, "3aa0ff")` au début de la charge, `Lueur.stop("ki")` à la fin.
Pour la fermeture du jeu, appelle `stopTout()` dans l'événement de fermeture du client, avant que le processus se termine.

### Vérifier
1. `GET /status` répond et `version` s'affiche : Lueur tourne.
2. Envoie chaque effet une fois : `200` = joué, `400` = le message `error` dit quoi corriger.
3. `playing` dans `/status` liste les effets en cours. Après `stopTout()`, elle doit être vide au bout d'une seconde (sauf notifications).

## 5. Autres exemples

### Python

```python
import json, socket, urllib.request
BASE = "http://127.0.0.1:6743"
urllib.request.urlopen(BASE + "/play?name=alerte&color=ff0000", timeout=1)
fx = {"base": "black", "steps": [{"ms": 800, "type": "wave", "color": "cyan", "axis": "up"}]}
urllib.request.urlopen(urllib.request.Request(BASE + "/play", json.dumps(fx).encode(),
                       {"Content-Type": "application/json"}), timeout=1)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.sendto(b"L" + bytes([255, 0, 0] * 54), ("127.0.0.1", 6744))   # tout rouge
```

### Recettes

- **Aura continue + coups :** `aura` sur le canal `aura` (étape `ms: 0`, `pulse` ou `fire`, `fade_out: 500`), puis les coups sur le canal `hit` avec une `priority` plus haute. Pour finir l'aura : `/stop?channel=aura`.
- **Jauge (vie, ki, chargement) :** soit un effet `fill` avec `from` / `to` passés en `vars`, soit l'UDP si la valeur change en continu.
- **Effet sur un seul appareil :** `"device": "souris"` à la racine de l'effet. Par exemple, la souris flashe quand on tire, sans toucher aux bandes.
- **Effet par personnage :** un seul fichier avec `"color": "$color"`, puis `/play?name=transformation&color=ffd000` (doré) ou `&color=3aa0ff` (bleu).

## Bonnes pratiques
- Vérifie qu'un effet passe : un `400` renvoie un message qui dit quoi corriger.
- Durées courtes pour les réactions (150–800 ms), `fade_out` pour un retour doux.
- Pas plus de ~60 frames UDP par seconde : au-delà, les LED ne suivent pas.
- Les bandes Robobloq affichent 30 images/s et 34 zones de couleur par image (au-delà, les LED voisines sont fusionnées) : un mouvement clair à la fois, peu d'étincelles (`density` 0.07 au plus), pas d'ondes trop rapides.
- Ne change pas la luminosité de l'utilisateur depuis le jeu : pour un moment fort, mets `"full": true` dans l'effet, tout revient seul ensuite.
