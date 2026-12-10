<h1 align="center">makit</h1>

<p align="center"><b>Un terminal haute performance pour les sessions d'IA.</b></p>

<h2 align="center">Claude Code, Codex et opencode dans un seul terminal.</h2>

<p align="center">
  makit est un terminal conçu pour les sessions de programmation avec l'IA. Il est natif et léger.<br>
  Lancez des sessions côte à côte, en volets et en onglets ; toutes les sessions passées sont dans la barre latérale,<br>
  à un clic de l'endroit où vous vous étiez arrêté, et celles qui vous attendent sont signalées.
</p>

[简体中文](README.zh-CN.md) | [English](README.md) | [日本語](README.ja.md) | [한국어](README.ko.md) | [Español](README.es.md) | Français | [Português](README.pt-BR.md) | [Deutsch](README.de.md) | [Site web](https://makit.unitysight.com/en/)

> Cette traduction est générée automatiquement et n'a pas encore été relue par des locuteurs natifs ; les corrections sont les bienvenues via les [Issues](https://github.com/nicholas-hoult/makit/issues) ou les PR.

<p align="center">
  <a href="#license"><img alt="Licence : MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <img alt="Plateforme : macOS et préversion Windows" src="https://img.shields.io/badge/platform-macOS%20%26%20Windows%20preview-lightgrey.svg">
  <img alt="Construit avec Rust" src="https://img.shields.io/badge/built%20with-Rust-orange.svg">
  <img alt="Statut : 0.1" src="https://img.shields.io/badge/version-0.1-green.svg">
</p>

<p align="center">
  <a href="#install">Installation</a> ·
  <a href="#quick-start">Démarrage rapide</a> ·
  <a href="#keyboard-shortcuts">Raccourcis</a> ·
  <a href="#what-it-touches-on-your-machine">Confidentialité</a> ·
  <a href="#build-from-source">Compiler depuis les sources</a>
</p>

**Natif et léger (installeur de 7,7 Mo).** Plusieurs beaux thèmes intégrés, avec prise en charge de l'import des thèmes iTerm2. Rust + GPUI, pas une page web déguisée. Entièrement local, rien n'est envoyé. **macOS + Windows (préversion), Linux arrive dans la 0.3.** Prend en charge **Claude Code**, **Codex** et **opencode**.

⭐ **Si makit vous est utile, un Star ou un Fork est le bienvenu.** Si quelque chose vous gêne ou si vous souhaitez une fonctionnalité, ouvrez simplement une [Issue](https://github.com/nicholas-hoult/makit/issues). Les PR sont également les bienvenues.

<p align="center">
  <img src="screenshots/dark.fr.jpg" alt="makit : une liste de sessions regroupées par date à gauche, des terminaux en volets à droite" width="900">
</p>

> **Trois choses à savoir d'emblée**
> - macOS est la version principale (un paquet universel pour Intel + Apple Silicon). Windows est une préversion ; Linux est prévu pour la 0.3.
> - **Signé et notarié** (à partir de la 0.2.7) : il s'ouvre d'un double-clic. Les versions antérieures à la 0.2.7 ne sont pas signées ; voir « Premier lancement » ci-dessous.
> - Vous devez avoir déjà installé Claude Code, Codex ou opencode sur votre machine. makit ne les remplace pas ; il ne fait que gérer leurs sessions.

---

## Pourquoi makit

Une session de programmation avec l'IA est une conversation qui vit dans une fenêtre de terminal. Fermez la fenêtre, renommez le dossier, redémarrez le Mac : la conversation est toujours sur le disque, mais plus rien n'y mène. Avec plusieurs projets en parallèle, impossible de savoir quelle fenêtre vous attend, et la session de mardi dernier est « quelque part ».

makit change l'unité : **la session est l'objet, pas la fenêtre.** Il lit les enregistrements de session que Claude Code, Codex et opencode écrivent déjà, de sorte que chaque session est listée quel que soit le terminal où elle a été lancée, avec son projet, son état et son historique, et qu'elle reste listée une fois la fenêtre disparue.

Unix a résolu le même problème pour les processus il y a longtemps avec le contrôle des tâches. Voici l'équivalent pour les sessions d'IA :

| Contrôle des tâches Unix | makit |
|---|---|
| `jobs` : liste les tâches et leur état | La liste des sessions : en cours / vous attend / inactive / arrêtée / archivée |
| `Stopped (tty input)` : bloquée en attendant votre intervention | **En attente d'approbation / de réponse**, avec une notification |
| `fg %n` : ramener une tâche au premier plan | Reprise en un clic, dans son répertoire d'origine |
| Fermez le terminal et la tâche disparaît | L'enregistrement de la session reste sur le disque : il survit à la fenêtre, à un redémarrage, à un dossier renommé |

## Ce qu'il fait

### Ne perdez plus jamais une session
Analyse `~/.claude` et `~/.codex`, regroupe les sessions par projet ou par état, et recherche dans toutes à la fois. Les sessions lancées dans n'importe quel terminal apparaissent, y compris celles qui se sont arrêtées il y a longtemps. Rien à migrer et rien n'est envoyé.

### Sachez qui vous attend
Un indicateur d'état sur chaque session, et une notification de bureau lorsque l'une d'elles a besoin d'une approbation ou d'une réponse (Claude Code ; installez le hook depuis les Réglages). Ouvrez dix sessions et regardez un seul endroit au lieu de dix fenêtres.

### Reprenez là où vous vous étiez arrêté
Reprenez une session dans son répertoire de travail d'origine. Si ce répertoire a été supprimé ou déplacé, makit reconstruit le lien afin qu'une session Claude Code ne soit pas « perdue ».

### Relisez avec réagencement du texte *(expérimental, désactivé par défaut)*
La sortie de l'agent est coupée en dur à la largeur à laquelle elle a été écrite. Activez la vue réagençable dans les Réglages et l'historique est remis en page à partir du fichier de session au fil du redimensionnement de la fenêtre, tandis que la partie en direct reste un vrai terminal.

### Terminaux en volets
Des volets en arbre que vous redimensionnez par glisser-déposer, pour surveiller plusieurs sessions sur un même écran.

## Et aussi

- **Léger** : Rust natif + GPUI, pas une page web emballée. Installeur de 7,7 Mo (architecture unique), environ 15 Mo en universel.
- **Rapide** : la liste des sessions est prête en 0,6 à 0,9 s avec jusqu'à 5 000 sessions ; chaque nouvel enregistrement dans une conversation très longue coûte environ 0,04 ms (données et méthode dans « Performances » ci-dessous).
- **Neuf langues** : chinois, anglais, japonais, coréen, espagnol, français, portugais, allemand et arabe (mise en page de gauche à droite pour l'instant). L'interface suit par défaut la langue du système ; changez-la dans les Réglages. Hormis le chinois et l'anglais, les textes sont traduits automatiquement et n'ont pas encore été relus par des locuteurs natifs ; les corrections sont donc les bienvenues.
- **Beau** : plusieurs beaux thèmes intégrés, avec prise en charge de l'import des thèmes iTerm2. Ils suivent le réglage clair / sombre du système.
- **Multiplateforme** : macOS + Windows (préversion), Linux arrive dans la 0.3.

<p align="center"><img src="screenshots/demo-search.fr.gif" alt="⌘K : rechercher toutes les sessions et en reprendre une" width="900"><br><sub>⌘K : rechercher toutes les sessions et en reprendre une</sub></p>

<p align="center"><img src="screenshots/demo-wait.gif" alt="Une session passe de « en cours » à « en attente d'approbation »" width="720"><br><sub>Une session passe de « en cours » à « en attente d'approbation »</sub></p>

<p align="center"><img src="screenshots/demo-switch.fr.gif" alt="Changement de volets et d'onglets" width="900"><br><sub>Changement de volets et d'onglets</sub></p>

### Captures d'écran

<table>
  <tr>
    <td><img src="screenshots/light.jpg" alt="Thème clair : GitHub Light"></td>
    <td><img src="screenshots/catppuccin.jpg" alt="Thème sombre : Catppuccin Mocha"></td>
    <td><img src="screenshots/dayfox.jpg" alt="Thème clair : Dayfox"></td>
  </tr>
  <tr>
    <td align="center">GitHub Light</td>
    <td align="center">Catppuccin Mocha</td>
    <td align="center">Dayfox</td>
  </tr>
</table>

### Performances

Avec une barre latérale de **1 200 sessions** (60 projets × 20 sessions) :

<p align="center">
  <img src="screenshots/stress-1200-sessions.fr.jpg" alt="Barre latérale avec 1 200 sessions" width="640">
</p>

**Taille**

| Indicateur | Mesure |
|---|---|
| Installeur (`.dmg`, architecture unique) | 7,7 Mo |
| Exécutable (architecture unique) | 18,9 Mo |
| Installeur universel (Intel + Apple Silicon) | environ 15 Mo |

**Démarrage et mémoire avec de nombreuses sessions**

« Liste des sessions prête » est le temps écoulé entre le démarrage du processus et le moment où la liste des sessions est disponible pour la barre latérale. « À froid » correspond au premier lancement (sans cache d'analyse), « à chaud » à la médiane (min–max) des lancements suivants. La mémoire est la mémoire résidente 8 s après le lancement.

| Scénario | Sessions | Sur disque | À froid | À chaud | Mémoire de makit |
|---|---|---|---|---|---|
| Petites sessions | 24 | 1 Mo | 561 ms | 616 (562–745) ms | 55 Mo |
| Petites sessions | 600 | 3 Mo | 778 ms | 594 (560–742) ms | 57 Mo |
| Petites sessions | 1 200 | 5 Mo | 736 ms | 691 (587–753) ms | 59 Mo |
| Petites sessions | 5 000 | 20 Mo | 1 049 ms | 890 (770–1 450) ms | 73 Mo |
| Sessions de 2 Mo | 200 | 401 Mo | 1 644 ms | 703 (513–1 325) ms | 57 Mo |
| Sessions de 1 Mo | 1 000 | 1 004 Mo | 3 258 ms | 1 519 (864–4 634) ms | 67 Mo |
| 8 volets de terminal, chacun avec un shell | 24 | 1 Mo | 595 ms | 724 (636–949) ms | 64 Mo (80 Mo avec les 8 shells) |

**Une conversation très longue** (ouverte dans la vue conversation : première lecture complète, puis coût de chaque enregistrement ajouté ensuite, 3 exécutions) :

| Fichier de session | Éléments de conversation | Première lecture complète | Chaque nouvel enregistrement ensuite |
|---|---|---|---|
| 5 Mo | 2 774 | 24–30 ms | 0,05–0,06 ms |
| 50 Mo | 27 733 | 230–236 ms | 0,04–0,05 ms |
| 200 Mo | 110 931 | 0,93–0,97 s | 0,04 ms |

**Conditions de test** : Intel Core i7-1068NG7 (2,3 GHz, 4 cœurs), macOS 26.6.2, build release, architecture unique. La machine n'était pas totalement au repos (un IDE et d'autres outils tournaient), d'où les plages.

**Remarques** :
- La première lecture d'une longue conversation est linéaire par rapport à sa taille. Chaque mise à jour *ultérieure* est en temps constant dans le cas courant (nouveaux enregistrements ajoutés à la fin de la conversation). Un retour en arrière, ou une réponse dont les blocs d'appels d'outils parallèles se ramifient, reconstruit la vue une fois, ce qui prend environ 23 ms à 50 Mo. Avant #269, chaque mise à jour reparcourait toute la conversation (environ 1,4 ms à 5 Mo, environ 110 ms à 200 Mo). Les chiffres de première lecture ont été remesurés sur la même machine à un autre moment ; ils ne sont donc pas strictement comparables à l'exécution précédente.
- Les fichiers de session sont synthétiques (enregistrements utilisateur / assistant alternés d'environ 1,7 Ko, chaînés comme dans une vraie session), et non de vraies conversations.
- « À chaud » utilise le cache d'analyse que makit a écrit lors de l'exécution précédente. Si une exécution a été interrompue avant que le cache ne soit écrit, le lancement suivant se comporte comme un lancement à froid, ce qui explique que la plage à chaud puisse être large.
- Ces chiffres proviennent d'une machine Intel. Apple Silicon n'a pas été testé et pourrait faire mieux.
- Pas encore mesurés : la latence de défilement et de recherche avec une liste énorme, le débit avec de très grosses sorties de terminal.
- Pour reproduire : `bash native/scripts/bench.sh` (utilise l'app empaquetée par `bundle.sh` ; pour un seul long fichier, utilisez `python3 native/scripts/fake-sessions.py /tmp/mk 1 1 en 51200`, qui produit une session de 50 Mo).

---

## Nom et histoire

**makit** a deux sens : *make it* (le faire arriver) et *make + kit* (une boîte à outils pour mener les choses à bien). Le slogan est **Make It Happen**.

L'origine est très concrète : c'est mercredi après-midi et vous travaillez sur la fonctionnalité de connexion. À l'écran, vous avez un éditeur, un terminal et deux ou trois sessions de programmation avec l'IA : l'une attend votre approbation, une autre vient de se terminer, une autre est restée en plan depuis hier. Le lendemain, vous ne vous rappelez plus où en était la discussion de la veille, et vous devez fouiller des dizaines de conversations pour retrouver celle sur la « connexion » ; ou bien les fenêtres de terminal sont éparpillées partout, et le seul moyen de savoir laquelle est encore active et laquelle vous attend est de les ouvrir une par une.

Les outils d'IA s'organisent autour des **sessions**, alors que les développeurs pensent en **tâches** : « la fonctionnalité de connexion est-elle terminée ? », et non « où est la session numéro 5 ? ». makit commence par l'étape la plus élémentaire : rassembler les sessions dispersées dans une seule interface, rendre leur état visible, et vous permettre de revenir à n'importe laquelle d'un clic.

---

<a id="install"></a>
## Installation

### Téléchargement

macOS dispose d'un paquet universel ; Intel et Apple Silicon partagent le même fichier. Un zip de préversion Windows est également joint à chaque version.

**[→ Télécharger la dernière version depuis Releases](https://github.com/nicholas-hoult/makit/releases/latest)** (`makit-<version>-universal.dmg`, environ 15 Mo ; `-arm64` et `-x64` font environ la moitié de cette taille, si vous connaissez la puce de votre Mac)

Téléchargez le `.dmg`, ouvrez-le, puis faites glisser makit dans Applications.

### Homebrew

```bash
brew install --cask nicholas-hoult/tap/makit
```

Homebrew installe la même app signée et notariée.

<a id="first-launch-unsigned-this-step-is-required"></a>
### Premier lancement

À partir de la 0.2.7, l'app est signée avec un Apple Developer ID et notariée par Apple : double-cliquez sur `makit.app` et elle s'ouvre. Rien à autoriser.

**Les versions antérieures (avant la 0.2.7) ne sont pas signées.** macOS les bloque au premier lancement ; choisissez l'une des deux options :

**Option 1 : l'autoriser dans les Réglages Système**

1. Double-cliquez sur `makit.app`. Un message « ne peut pas être ouvert » s'affiche ; cliquez sur « OK »
2. Ouvrez **Réglages Système → Confidentialité et sécurité** et faites défiler vers le bas ; vous verrez « makit a été bloqué »
3. Cliquez sur **Ouvrir quand même**, puis confirmez une seconde fois

**Option 2 : supprimer l'indicateur de quarantaine en ligne de commande**

Si le message indique « **est endommagé et ne peut pas être ouvert** » (courant pour les paquets téléchargés via un navigateur), exécutez :

```bash
xattr -dr com.apple.quarantine /Applications/makit.app
```

Double-cliquez ensuite pour l'ouvrir normalement.

> Ces étapes ne concernent que les versions non signées. Si cela ne vous convient pas, tout le code source est ici et vous pouvez le compiler vous-même (voir la fin de cette page).

### Prérequis

makit gère des CLI d'IA **que vous avez déjà installés**, il vous en faut donc au moins un :

- [Claude Code](https://claude.ai/code)
- [Codex](https://github.com/openai/codex)
- [opencode](https://opencode.ai)

Si aucun n'est installé, makit sera vide à l'ouverture.

---

<a id="quick-start"></a>
## Démarrage rapide

1. Ouvrez makit ; les sessions trouvées sont listées à gauche
2. `⌘K` pour rechercher un projet ou une tâche, Entrée pour reprendre
3. `⌘T` ouvre un nouvel onglet de terminal ; vous pouvez aussi y taper simplement `claude` ou `codex`
4. `⌘D` divise gauche/droite pour voir deux sessions sur un même écran

---

<a id="keyboard-shortcuts"></a>
## Raccourcis clavier

Les plus courants :

| Touche | Action |
|---|---|
| `⌘K` | Palette de commandes : rechercher des projets / tâches, Entrée pour reprendre une session |
| `⌘T` | Nouvel onglet de terminal |
| `⌘D` / `⌘⇧D` | Diviser gauche/droite / haut/bas |
| `⌘L` | Localiser la session de l'onglet actuel dans la barre latérale |
| `⌘,` | Réglages |

<details>
<summary>Tous les raccourcis</summary>

**Sessions**

| Touche | Action |
|---|---|
| `⌘K` | Palette de commandes : rechercher des projets / tâches, Entrée pour reprendre une session |
| `⌘⇧F` | Placer le focus sur le champ de recherche de la barre latérale |
| `⌘L` | Localiser la session de l'onglet actuel dans la barre latérale |
| `⌘B` | Réduire / développer la barre latérale |
| `⌘I` | Centre de notifications |
| `⌘R` | Réanalyser la liste des sessions |
| `⌘,` | Réglages |

**Onglets**

| Touche | Action |
|---|---|
| `⌘T` | Nouvel onglet de terminal |
| `⌘W` | Fermer l'onglet actuel (avec les processus qui s'y exécutent) |
| `⌘1` ~ `⌘9` | Passer au N-ième onglet du volet actuel |
| `⌘[` `⌘]`, `⌘←` `⌘→` | Onglet précédent / suivant (avec retour au début) |
| `⌃Tab`, `⌃⇧Tab` | Identique à ci-dessus |

**Volets**

| Touche | Action |
|---|---|
| `⌘D` | Diviser gauche/droite |
| `⌘⇧D` | Diviser haut/bas |
| `⌥⌘1` ~ `⌥⌘9` | Passer au N-ième volet |
| `⌥⌘` + touches fléchées | Passer au volet adjacent |
| `⌥⌘↩` | Agrandir / restaurer le volet actuel |

**Dans le terminal**

| Touche | Action |
|---|---|
| `⌘F` | Rechercher dans le terminal actuel |
| `⌘=` `⌘-` `⌘0` | Augmenter / diminuer / réinitialiser la taille de police |
| `⌘` + clic sur un chemin | Ouvrir ce fichier ou ce répertoire (les chemins relatifs sont résolus par rapport au répertoire courant) |

> **Les combinaisons commençant par `⌃` ne sont jamais interceptées** : `⌃C`, `⌃R`, `⌃L`, `⌃D`, etc. parviennent au programme du terminal sans modification ; makit ne les capture pas. La seule exception est `⌃Tab` pour changer d'onglet.

La liste complète se trouve dans le panneau Réglages de l'app.

</details>

---

## Quels CLI d'IA sont pris en charge

Trois, mais **leurs capacités diffèrent** ; veuillez donc lire ceci avant l'installation :

| | Claude Code | Codex | opencode |
|---|---|---|---|
| Analyse des sessions existantes sur cette machine | ✅ | ✅ | ✅ |
| Reprise des sessions passées | ✅ | ✅ | ✅ |
| Démarrage de nouvelles sessions | ✅ | ✅ | ✅ |
| État « en cours » | ✅ | ✅ (tant qu'un processus codex a la session ouverte) | ✅ |
| État « occupé » | ✅ | ❌ affiché comme inactif | ✅ |
| État « vous attend » | ✅ | ❌ | ❌ |
| Notifications de bureau | ✅ | ❌ | ❌ |
| Carte de détails au survol (répertoire, branche, premier / dernier sujet) | ✅ | ✅ | non vérifié |
| Reprise après suppression du répertoire de lancement | ✅ | N/A (Codex n'indexe pas les sessions par répertoire) | non vérifié |

**Pourquoi cette asymétrie** : Claude Code écrit son état en direct dans `~/.claude/sessions/<pid>.json`, que makit lit. Codex n'a pas d'équivalent ; makit voit donc seulement si un processus codex a la session ouverte : en cours ou inactive, jamais occupée ni en attente. opencode conserve ses sessions dans une base SQLite, que makit lit en lecture seule (via la bibliothèque SQLite du système) pour afficher les états « en cours » et « occupé ».

Les chemins Codex et opencode ont été moins testés sur de vraies machines que Claude Code ; considérez l'affichage de leur état comme approximatif.

Les autres CLI (Gemini, etc.) ne sont pas pris en charge pour l'instant.

---

<a id="what-it-touches-on-your-machine"></a>
## Ce que makit touche sur votre machine

Une app qui lit `~/.claude` — vous avez le droit de savoir exactement ce qu'elle fait. Voici tout :

**Lectures**

- `~/.claude/projects/`, `~/.claude/sessions/`, `~/.codex/sessions/`, et la base SQLite d'opencode (en lecture seule) — analyse les sessions existantes pour construire la liste et les états

**Écritures**

- `~/.claude/makit/` — les données propres à makit : réglages, enregistrements d'archive, cache d'icônes, journaux (`logs/`, seuls les 7 derniers jours sont conservés, sans contenu de conversation), et le socket utilisé pour la communication avec le hook. Le supprimer n'affecte pas vos sessions
- `~/.claude/projects/` — **uniquement lorsque vous cliquez sur « reprendre » pour une session Claude Code dont le répertoire de lancement a été supprimé / renommé**, makit crée ici un lien symbolique, afin que Claude Code retrouve la conversation à son emplacement d'origine ; il n'écrit pas ici autrement
- `~/.claude/settings.json` — **écrit uniquement lorsque vous cliquez sur le bouton « Installer le hook »**. Si vous n'installez pas le hook, makit n'en modifie pas un seul caractère

**Lien de session local (désactivé par défaut)**

- Uniquement après avoir activé « Autoriser d'autres programmes de ce Mac à lire mes sessions » dans les réglages : makit écoute sur `~/.makit/link.sock` (le répertoire est en 0700 et le socket en 0600, de sorte que seul votre propre utilisateur peut s'y connecter). Les autres programmes de cette machine peuvent alors lister vos sessions et lire leurs conversations, **en lecture seule** ; rien ne peut être saisi dans une session par ce biais. Désactiver ce réglage ferme le socket et supprime le fichier aussitôt.
- Un second réglage distinct, « Les autoriser aussi à répondre aux sessions et à les approuver » (désactivé par défaut, nécessite le premier), permet à ces programmes de saisir une réponse dans une session qui vous attend, ou d'approuver / refuser une demande d'autorisation. Cela n'écrit que dans les sessions ouvertes dans un onglet makit, et seulement lorsque la session est à une invite, jamais pendant qu'elle travaille.

**Réseau**

- Une seule requête : la première fois qu'une icône d'outil est affichée, il télécharge le favicon depuis `anthropic.com` / `openai.com`, le stocke localement et ne le redemande jamais
- Rien n'est envoyé, il n'y a pas de télémétrie et pas de compte

**Processus**

- Pour les terminaux que vous ouvrez dans makit, **fermer l'onglet ferme tout ce qu'il contient** — y compris les processus d'arrière-plan que vous avez lancés à la main dans cet onglet (un serveur de développement, par exemple). C'est voulu : un onglet est une session, et il ne doit pas continuer à consommer de la mémoire et des tokens en arrière-plan après sa fermeture. Lancez en dehors de makit les processus que vous voulez conserver.

---

## FAQ

### En quoi est-ce différent d'un terminal ou d'un multiplexeur ?
makit inclut bien des terminaux en volets, mais il est organisé autour des sessions, et non des fenêtres : il liste les sessions lancées n'importe où, conserve leur historique et vous dit laquelle attend. Utilisez-le avec le terminal que vous préférez.

### Quels agents sont pris en charge ?
Claude Code, Codex et opencode. Les sessions des trois peuvent être listées et reprises. L'état « vous attend » et les notifications ne sont disponibles que pour Claude Code pour l'instant.

### Envoie-t-il mes sessions quelque part ?
Non. Il lit des fichiers locaux. La vérification des mises à jour ne demande que les informations de version ; rien sur vos sessions, vos chemins ou vos projets n'est envoyé.

### Est-il signé ?
Oui, à partir de la 0.2.7 : signé avec un Apple Developer ID et notarié par Apple. Le certificat porte le nom légal de l'auteur, car il s'agit d'un compte de développeur individuel. Les versions antérieures à la 0.2.7 ne sont pas signées ; les étapes pour les ouvrir figurent dans « Premier lancement ».

---

## Problèmes connus

Il n'y a actuellement aucun problème bloquant confirmé. Si vous rencontrez un problème, ouvrez une issue en indiquant la version de makit (Réglages → À propos), votre version de macOS et le contenu de « Copier les diagnostics ».

---

## Feuille de route

- [x] Analyse des sessions, reprise, affichage de l'état
- [x] Terminaux en volets, glisser-déposer des onglets
- [x] Palette de commandes et recherche
- [x] La fermeture d'un onglet nettoie entièrement le processus de la session
- [ ] Guide de premier lancement
- [ ] Notifications de mise à jour
- [x] Préversion Windows (zip joint à chaque version)
- [ ] Linux (0.3)

---

<a id="build-from-source"></a>
## Compiler depuis les sources

```bash
git clone https://github.com/nicholas-hoult/makit.git
cd makit

# Development mode (use --fast for everyday work: dependencies are optimized, your own code stays debug; the first build takes a few minutes to twenty-some minutes)
bash native/scripts/dev.sh --fast

# Package the .app (release build, signed locally)
bash native/scripts/bundle.sh
# Output is at .worktrees/.target-gpui/release/bundle/makit.app (when run in the main directory); without .worktrees it is at native/target/release/bundle/
```

Prérequis : macOS, Rust stable.

Lancer les tests :

```bash
cargo test --manifest-path native/Cargo.toml   # main app
cargo test --manifest-path core/Cargo.toml     # session scanning, resume, and other core logic
```

---

## Pile technique

Du Rust pur : l'interface est [GPUI](https://www.gpui.rs/) (le framework d'interface de Zed), et le cœur du terminal est [alacritty_terminal](https://github.com/alacritty/alacritty). Le résultat de la compilation est un `.app` autonome ; Node et Rust ne sont plus nécessaires après l'installation.

---

## Contribuer

- ⭐ Si makit vous est utile, donnez-lui un **Star** ; si vous voulez modifier quelque chose, faites un **Fork** et bricolez librement
- Si vous rencontrez un problème ou souhaitez une nouvelle fonctionnalité, ouvrez une [Issue](https://github.com/nicholas-hoult/makit/issues) (le modèle vous rappelle de joindre la version et les diagnostics)
- Si vous voulez que vos modifications soient intégrées, ouvrez simplement une PR ; pour les changements plus importants, ouvrez d'abord une Issue pour en discuter

---

<a id="license"></a>
## Licence

Double licence, à votre choix :

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

Sauf indication explicite contraire de votre part, toute contribution que vous soumettez à ce projet est publiée sous la double licence ci-dessus, sans conditions supplémentaires.

Licences tierces : [dépendances Rust](THIRD_PARTY_LICENSES.md), [thèmes de couleurs intégrés](THIRD_PARTY_THEMES.md).

## Remerciements

- [GPUI](https://www.gpui.rs/), [alacritty_terminal](https://github.com/alacritty/alacritty) — le fondement de cette app
- [Claude Code](https://claude.ai/code) — la façon de travailler qu'il a apportée est venue en premier, et ce n'est qu'ensuite qu'est apparu le besoin de gérer cette façon de travailler
