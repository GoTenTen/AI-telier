# Le guide de l'Ai-telier

Pour installer l'app, voir [INSTALL.md](../INSTALL.md).

## Qui fait quoi

| Nom | Son rôle |
|---|---|
| **Session libre** | Une discussion ouverte. Elle sert de **chef d'orchestre** : elle lance les autres, relit et rend compte. |
| **Tâche** | Une session Claude Code sur un travail précis, dans sa copie et sa branche. |
| **Super agent** | Antigravity ou Claude, seul sur une grosse tâche. Il peut lancer ses propres sub agents. |
| **Sub agent** | Une session Claude lancée par un chef ou un super agent. Tu valides chaque lancement. |
| **Agent local** | Un petit modèle gratuit, sur ta carte graphique. |

## Se repérer

- **Accueil** : ce qui attend ta réponse d'abord, puis ce qui travaille, puis ce qui est en pause.
- **Travail** : les discussions, en trois vues. *Roulette* (une au milieu, les autres
  derrière), *Grille* (toutes côte à côte) et *Équipe* (qui a lancé qui, une équipe à la fois ; les autres
  attendent dans la barre du bas, un clic échange les places).
- **Mes projets** : n'importe quel dossier (un jeu, un site, des scripts). La page d'un projet
  montre ses discussions, ses tests, ses commits et ses notes. Pour un jeu Roblox, Rojo se lance
  là ou sous le nom du projet, dans le menu.
- **Modèles 3D** : les objets faits avec Blender.
- En bas du menu : Connexions, Modèle local, Terminal, Paramètres et Arrêter.
- **Ctrl+K** cherche partout. **Ctrl+F** cherche dans la discussion. **Ctrl+Tab** passe à la suivante.
- **Prédiction** : quand Claude devine ton prochain message, il l'affiche en gris dans la ligne
  d'écriture vide. **Tab** ou **→** l'écrit ; tu peux le changer, puis Entrée l'envoie.

Fermer une discussion ne la perd pas : elle reste en pause, et un clic la reprend. Les données
sont dans `.atelier\app`, dans ton profil Windows.

## Voir une maquette

Demande une maquette à une session : une carte apparaît dans la discussion. Un clic l'ouvre à
droite, dans l'app. Tu peux y cliquer, l'agrandir, la recharger ou la fermer. Si l'agent la
corrige, elle se met à jour toute seule.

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
  locaux affichent leur durée. La liste « En cours » les montre aussi.
- **Pause** ferme la session ; la copie et la conversation restent. Un clic
  sur la tâche dans le menu la reprend là où elle en était, même après
  avoir redémarré l'Atelier.
- **Supprimer** efface la copie et la branche.
- Rien ne va dans `main` ni sur GitHub tout seul : quand une tâche est
  prête, demande à Claude (session libre) de relire et de fusionner sa
  branche.
- Les copies des tâches sont dans `.atelier` de ton profil (hors du
  dossier de l'Atelier, sinon Claude y lirait les consignes du chef
  d'orchestre).
- Chaque session compte sur ton abonnement Claude, comme une session
  normale.

## Super agents et chef

**Nouveau super agent** : un super agent travaille seul sur une mission, dans sa
copie et sa branche, et rend un seul compte rendu. Il modifie sa copie, lance les
tests et fait ses commits sans rien demander ; pour toute autre commande, il
demande à son **chef**, qui dit oui ou non (push, fusion et suppressions sont
refusés de toute façon).

- **L'IA des super agents** se choisit dans **Paramètres → Agents** : Antigravity par défaut (le calcul se fait chez Google), ou un de tes
  comptes Claude (sur ton forfait Claude). Les mêmes règles et le même garde des
  commandes s'appliquent aux deux.
- **Le chef** est une session libre : Claude par défaut, ou Antigravity. Quand
  plusieurs sont ouvertes, le menu « Chef » du même endroit choisit laquelle.

## Connexions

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

## Le modèle local

- **Le modèle se choisit dans Modèle local** (« Changer de modèle ») : un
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

## Ce que fait un agent local

C'est OpenCode (`vendor/opencode`) qui fait le travail. Il ne peut lire et
écrire que dans sa copie de travail (dans `.atelier\agents` de ton profil),
et ne lance qu'une commande : les tests du projet. Avant de commencer, il
lit une fiche de consignes (`rust/assets/agent.md`, plus
`rust/assets/luau.md` pour un projet Roblox) : les pièges vus pendant les
essais.

**Quand il bloque**, l'Atelier le met en pause et pose **une** question
courte à Claude (Opus, sans outils) avec sa tâche, ses changements et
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

## Ce que vaut ton forfait

En bas du menu, chaque compte connecté montre sa limite de 5 heures (4 comptes au plus ; les autres
sont sur la page). Un clic déplie aussi la semaine, avec
l'heure où chaque limite repart ; un autre clic replie. « Voir tout le détail » ouvre la page
Consommation : où en sont tes forfaits, ce que vaut 100 % en tokens, et tes dernières tranches de 5 heures. Une barre hachurée est
une tranche où rien n'a été fait sur ce PC.

Quand l'app est ouverte, elle tient à jour `.atelier\app\consommation.json`, dans ton profil
Windows. Pour chaque IA reliée et chaque tranche de 5 heures, il dit la date du dernier relevé, le
pourcentage de la tranche et de la semaine, et les tokens dépensés depuis le 0 %. En haut, une
estimation des tokens qu'il faut pour arriver à 100 %.

Il ne contient que des nombres, jamais tes conversations, et reste sur ton PC. Seul ce qui est
fait sur ce PC est compté : une discussion sur le site fait monter le pourcentage, pas les tokens.
