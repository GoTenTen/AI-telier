# Atelier

> **Version Rust, sans navigateur** : le dossier `rust/` contient l'app native
> (un seul `Ai-telier.exe`, environ 100 Mo de mémoire avec deux terminaux, contre
> environ 700 Mo pour la version Python et sa fenêtre Edge). Elle fait tout ce
> que décrit ce fichier, gère Claude Code et Antigravity CLI, et plusieurs comptes.
> Compiler : `cd rust && cargo build --release`. Tests : `cargo test`, et le
> vrai essai de bout en bout : `cargo test --test real -- --ignored --nocapture`.
> Où en est le travail et la suite : [`docs/HANDOFF.md`](docs/HANDOFF.md).
> Ses données sont dans `.atelier\app` du profil ; au premier lancement elle
> reprend les projets et les tâches de la version Python.
>
> **Installer sur un autre PC, à la main : voir [INSTALL.md](INSTALL.md).**

Des agents locaux (OpenCode avec le modèle Bonsai 2 27B, sur ta carte
graphique) qui travaillent sur un projet, chacun dans sa copie et sa
branche, avec Claude Code comme chef d'orchestre.

## Lancer

**Clic sur l'icône épinglée, ou double-clic sur `Atelier.pyw`.** L'Atelier
s'ouvre dans sa propre fenêtre (http://127.0.0.1:7878). S'il tourne déjà,
le clic rouvre juste la fenêtre. **Nouvel agent** : une tâche, et
l'agent part ; chaque colonne montre ce qu'il fait, sa vitesse et ses
changements. Fermer la fenêtre arrête l'Atelier (au bout de 2 min 30), le
bouton **Arrêter** tout de suite. Journal : `data/atelier.log`.

**Barre des tâches** : clic droit sur `Atelier.lnk` (dans ce dossier), puis
« Épingler à la barre des tâches ».

- **Le modèle se choisit dans l'onglet Modèle** (« Changer de modèle ») : un
  fichier `.gguf` et le `llama-server.exe` qui le lance, ou à défaut le nom
  d'un modèle déjà téléchargé dans Ollama. Le modèle est arrêté pour en changer.
- Par défaut : `C:\Dev\tools-ext\models\Ternary-Bonsai-2-27B-PTQ1_0.gguf`,
  lancé par la version de llama.cpp de son fabricant
  (`C:\Dev\tools-ext\llama-prism\`), réflexion « moyen » (à fond, il tourne
  en rond). Sa mémoire de travail (82 000 mots-machine) est rangée en
  format compact : environ 8,7 Go de la carte en tout, le processeur reste
  libre. Avec moins de place, OpenCode résumait la conversation tous les
  deux ou trois fichiers et l'agent relisait tout sans jamais écrire.
- **Un agent à la fois** : les suivants attendent leur tour (« en attente »).
  Le modèle n'est chargé qu'une fois, mais chaque agent en plus demanderait
  sa propre mémoire de travail, au-delà des 10 Go qu'on s'est fixés.
- Sans fichier `.gguf`, l'Atelier prend le modèle Ollama indiqué, s'il y en a un.

## Plusieurs tâches en parallèle

**Nouvelle tâche** : tu écris la tâche, Claude Code s'en charge dans un
panneau, dans **sa propre copie** du projet et sur **sa propre branche**
(`atelier/<id>`), partie de la branche en cours. Lances-en plusieurs : elles
avancent en même temps sans se gêner (donne-leur des fichiers différents).
Chaque session te pose ses questions dans son panneau.

- **Agents locaux** : chaque tâche confie d'elle-même les petits morceaux
  de code aux agents locaux (gratuits, sur ta carte graphique) plutôt qu'à
  des assistants Claude, qui comptent sur ton abonnement. Ils partent de sa
  branche ; elle relit leur travail, garde le bon (elle le fusionne dans sa
  branche) et refait elle-même ce qui est raté. Leurs colonnes portent
  « pour une tâche » ; supprimer la tâche les supprime aussi.

- **Images** : dans la case « Images » de « Nouvelle tâche », colle-les (Ctrl+V),
  glisse-les, ou clique pour les choisir (10 au plus, PNG, JPEG, GIF,
  WebP). Claude les regarde ; elles restent hors de la copie du projet,
  donc jamais commitées, et partent avec la tâche quand tu la supprimes.
- Les tâches réutilisent quelques dossiers fixes (`tache-1`, `tache-2`…) :
  Claude ne demande qu'une fois par dossier si tu lui fais confiance ;
  réponds oui (c'est une copie de ton projet).
- **Changements** : ce que la tâche a fait depuis son départ.
- **Temps** : chaque panneau affiche le temps de travail de Claude (le
  temps où il a vraiment travaillé, pauses comprises d'une fois sur
  l'autre) ; au survol, depuis quand la tâche est lancée. Les agents
  locaux affichent leur durée. La liste « Ouvert » les montre aussi.
- **Pause** ferme la session ; la copie et la conversation restent. Un clic
  sur la tâche dans « Ouvert » la reprend là où elle en était, même après
  avoir redémarré l'Atelier.
- **Supprimer** efface la copie et la branche.
- Rien ne va dans `main` ni sur GitHub tout seul : quand une tâche est
  prête, demande à Claude (session libre) de relire et de fusionner sa
  branche.
- Les copies des tâches sont dans `.atelier` de ton profil (hors du
  dossier de l'Atelier, sinon Claude y lirait les consignes du chef
  d'orchestre) ; `uninstall.py` les enlève aussi.
- Chaque session compte sur ton abonnement Claude, comme une session
  normale.

## Super agents et chef

**Nouvelle mission** : un super agent travaille seul sur une mission, dans sa
copie et sa branche, et rend un seul compte rendu. Il modifie sa copie, lance les
tests et fait ses commits sans rien demander ; pour toute autre commande, il
demande à son **chef**, qui dit oui ou non (push, fusion et suppressions sont
refusés de toute façon).

- **L'IA des super agents** se choisit dans la carte « Super agents » (réglage
  « IA ») : Antigravity par défaut (le calcul se fait chez Google), ou un de tes
  comptes Claude (sur ton forfait Claude). Les mêmes règles et le même garde des
  commandes s'appliquent aux deux.
- **Le chef** est une session libre : Claude par défaut, ou Antigravity. Quand
  plusieurs sont ouvertes, le menu « Chef » de la même carte choisit laquelle.

## La barre de gauche

En haut, le **projet en cours** (clic : l'onglet Projets). Les nouvelles
tâches et les nouveaux agents travaillent dessus. Puis trois onglets :

- **Travail** :
  - **Claude Code** : le modèle (Opus, Sonnet, Haiku, Fable) et l'effort des
    prochaines sessions, **Nouvelle tâche** et **Session libre**. Dans une
    session déjà ouverte, les deux menus en haut de son panneau changent son
    modèle et son effort sur le moment.
  - **Agents locaux** : l'effort, c'est le temps qu'un agent a avant
    d'abandonner (bas 10 min, moyen 30, haut 60), puis **Nouvel agent**
    (avec un titre, facultatif, affiché en haut de sa colonne). Claude, lui,
    donne toujours un titre à ses agents et les lance à la file indienne :
    un par fonctionnalité, le suivant quand le précédent est relu et
    fusionné.
  - **Sub agents Claude** : le chef peut lancer lui-même une session Claude Code
    en parallèle, dans son panneau, sa copie et sa branche (tu valides chaque
    lancement). Ce n'est pas un super agent : elle compte sur ton forfait Claude
    et envoie son compte rendu au chef.
  - **En cours** : tout ce qui tourne ; un clic amène le panneau à l'écran.
    Le nombre de sessions qui t'attendent s'affiche sur l'onglet.
- **Projets** :
  - le projet en cours : son dossier, sa branche, ses **tests** (bouton
    Tester ; clic sur le résultat pour tout lire). Pour un projet Roblox,
    **Rojo** (bouton Lancer / Arrêter ; un Rojo lancé ailleurs est juste
    signalé ; celui lancé d'ici s'arrête avec l'Atelier, journal
    `data/rojo.log`) et si **Studio** est ouvert ;
  - tous les projets : un clic en fait le projet en cours ; **Retirer**
    l'enlève de l'Atelier sans toucher à son dossier ;
  - **Ajouter un dossier** : n'importe quel dossier de travail (un jeu, un
    site, des scripts…), avec sa commande de test si tu en as une. Les
    tâches ont besoin de git : pour un dossier qui n'y est pas encore,
    l'Atelier propose de le préparer (`git init` et un premier commit, rien
    n'est supprimé).
- **Connexions** : ce que l'Ai-telier relie, avec un point vert quand c'est
  branché. **Roblox Studio** (Relier à Studio : Rojo, Studio, puis le Connect
  du plugin), **Blender** (Ouvrir Blender : l'Ai-telier y ajoute son module, sans
  fenêtre, puis l'ouvre ; les sessions Claude ont alors `blender_scene`,
  `blender_object`, `blender_look` et `blender_run`, ce dernier demandé à chaque
  fois), **GitHub** (Vérifier), et les comptes **Claude Code** et **Antigravity**
  (Se connecter : une carte suit la connexion jusqu'au bout). Blender s'installe
  dans `%LOCALAPPDATA%\Programs\Blender` ; le module vient de
  [blender-mcp](https://github.com/ahujasid/blender-mcp) (MIT), dans
  `rust/assets/blender`.
- **Panneau Blender** (Connexions, « Voir Blender ici », ou de lui-même dès qu'une
  session Claude se sert de Blender) : Blender tourne sans fenêtre et sa scène
  s'affiche à côté des sessions ; on la fait tourner en glissant, on zoome à la
  molette. La scène est sauvée après chaque changement dans
  `~/.atelier/app/blender/scene.blend`. « Ouvrir dans Blender » la passe dans la
  vraie fenêtre de Blender ; « Fermer » arrête ce Blender sans fenêtre.
- **Modèle** : **Lancer le modèle / Arrêter le modèle** (il ne démarre jamais
  tout seul : tant qu'il est arrêté, la carte graphique reste libre et aucun
  agent local ne peut partir), sa vitesse, la mémoire et la charge de la
  carte graphique (la mémoire est aussi en bas de la barre).

Tout en bas : ton **compte Claude** (Claude Pro…) avec le modèle et
l'effort des prochaines sessions, et ta **consommation du forfait**
(la session de 5 h et la semaine, avec l'heure où elles repartent à zéro),
comme `/usage` : relue toutes les 5 minutes, ou d'un clic ; elle ne coûte
rien. Puis **Terminal** (un Git Bash) et **Arrêter** l'Atelier. Chaque panneau Claude affiche aussi le modèle
qu'il utilise **vraiment** (par exemple Opus 5.5), lu dans sa
conversation, même après un `/model`.

Les choix sont gardés pour la prochaine fois (`data/config.json`).

## Terminaux dans la fenêtre

Claude Code et les terminaux s'ouvrent dans des panneaux, à côté des
colonnes des agents. Plusieurs à la fois si tu veux ; « Fermer » sur un
panneau l'arrête. Ils s'arrêtent tous avec l'Atelier.
(pywinpty et xterm.js, rangés dans `vendor/` et `atelier/static/`.)

## Avec Claude Code

**Session libre** dans l'Atelier : il s'ouvre dans ce dossier, avec ses
consignes (`CLAUDE.md`) et ses outils (`.mcp.json`) : lancer un agent, lire
son journal, voir ses changements, l'arrêter, le supprimer. La première fois,
il demande de se connecter à ton compte Claude, puis de faire confiance au
dossier et à l'outil `atelier` : réponds oui.

## Ce que fait un agent

C'est OpenCode (`vendor/opencode`) qui fait le travail. Il ne peut lire et
écrire que dans sa copie de travail (dans `.atelier\agents` de ton profil),
et ne lance qu'une commande : les tests du projet. Avant de commencer, il
lit une fiche de consignes (`atelier/notes/agent.md`, plus
`atelier/notes/luau.md` pour un projet Roblox) : les pièges vus pendant les
essais.

**Quand il bloque**, l'Atelier le met en pause et pose **une** question
courte à Claude (Opus 5.5, sans outils) avec sa tâche, ses changements et
l'erreur ; la réponse lui est donnée et il reprend là où il en était. Il
bloque quand le même test échoue deux fois de suite, qu'il relit trois fois
le même fichier sans rien changer, qu'il n'écrit rien pendant 7 minutes, ou
qu'il le demande lui-même (une ligne `HELP:`). Trois questions au plus par
agent ; sa colonne affiche « aide 1 / 3 » et les échanges dans son journal.

Dès qu'un agent s'arrête (fini, échoué ou arrêté), Claude le sait
(`wait_agent`) et passe à la suite, sans attendre un commit qui ne
viendrait pas.

Quand il a fini, ses changements sont
enregistrés sur sa branche `atelier/<id>`. Rien ne touche `main`. Lancé par
une tâche, il part de la branche de cette tâche, qui fusionne son travail
si elle le garde.

## Désinstaller

```bash
python uninstall.py           # copies de travail, branches atelier/*, données
python uninstall.py --ollama  # en plus : le réglage OLLAMA_NUM_PARALLEL
```

Puis détacher l'Atelier de la barre des tâches (clic droit, « Détacher ») et
supprimer le dossier `C:\Dev\Atelier`. Un modèle choisi dans Ollama y reste :
`ollama rm <nom>` pour l'enlever. Les
modèles et les llama.cpp sont dans `C:\Dev\tools-ext` : supprime ce dossier
si plus rien ne s'en sert. Rien d'autre n'a été installé pour l'Atelier :
pas de paquet, pas de registre.

Claude Code a son propre installeur (dans `.local\bin` de ton profil) : le
garder ou non ne change rien à l'Atelier. Ne supprime pas le dossier
`.claude` de ton profil : l'app Claude s'en sert aussi.
