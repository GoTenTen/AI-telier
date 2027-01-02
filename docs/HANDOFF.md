# Handoff — où en est l'Ai-telier

À lire en reprenant le travail sur un autre PC (ou dans une nouvelle session
Claude Code). Mis à jour le 2026-12-20.

## À lire en premier (nouvelle discussion)

**Où on en est.** Tout ce qui est fini est dans `main`, et rien n'est en cours.
Derniers ajouts : vue Équipe, super agents qui lancent leurs sub agents, trois
points jaunes et cartouche qui s'avance pour répondre (les trois dernières
sections de ce fichier). À faire ensuite, quand le joueur le demande : Codex.

**Le joueur.** Français, sans expérience du code. Réponses en français, simples
et courtes, sans jargon. Il valide l'esthétique sur des **maquettes dans le
chat** avant qu'on code ; ses croquis se suivent à la lettre. Pas d'emoji dans
l'app. Il utilise le thème sombre, l'accent bleu, la roulette, le mode
esthétique et le fond animé, sur un écran à 279 Hz.

**Les règles.**
- `main` ne bouge que s'il dit « merge ». Une branche par fonctionnalité.
- **`C:\Dev\Atelier-rust` reste toujours sur `main`**, sans modification : le
  bouton de mise à jour de l'app s'en sert et refuse sinon. On travaille dans une
  copie à part :
  `git -C C:/Dev/Atelier-rust worktree add --detach <dossier temporaire>/work origin/main`
  puis `git switch -c claude/<nom>` dedans. On peut y garder
  `CARGO_TARGET_DIR=C:/Dev/Atelier-rust/rust/target` (compilation bien plus courte)
  tant qu'une seule copie compile en debug ; sinon, voir plus bas.
- « merge » : dans un worktree temporaire sur `origin/main`,
  `git merge --no-ff <branche>`, vérifier que l'arbre obtenu est celui de la
  branche testée, `git push origin HEAD:main`, retirer le worktree. Puis supprimer la
  branche fusionnée (`git branch -d`, voir `CLAUDE.md`). Jamais de
  push forcé. Le joueur installe ensuite lui-même : **Paramètres → mise à jour →
  Redémarrer**. On ne touche pas au `main` local.
- Version « release » seulement s'il dit « compil », et jamais pendant que
  l'app tourne (`tasklist //FI "IMAGENAME eq Ai-telier.exe"`).
- Il se sert du PC en même temps : aucune fenêtre ouverte sur son bureau. On
  teste sans fenêtre et on regarde des images (`--probe`). On n'arrête que les
  programmes qu'on a lancés.
- Demander avant tout téléchargement ou programme nouveau. Déjà acceptés : modèles GGUF,
  llama.cpp de PrismML, crates Rust, Node.js, Antigravity CLI, Whisper, Blender
  et Blender MCP. **Codex CLI : pas encore demandé.** Graphify et Obsidian : non.
- Ne jamais changer les réglages ou les MCP de Claude, ni accepter à sa place
  une fenêtre de confiance ou une connexion. Jamais de clé ou de mot de passe dans
  le chat ou le dépôt. Pas d'autorisation générale pour les agents.
- Antigravity : après un changement de ses arguments de lancement,
  `cargo test --test real a_real_mission -- --ignored`. Jamais `--add-dir`.
- Côté couleurs : le menu de gauche reste sombre, sans fond coloré ; le néon de
  « Nouvelle tâche » reste ; les boules des liens sont unies, de même taille, sans traînée.

**Les outils** (depuis `rust/`) :
- `bash tools/test_all.sh` : compile et lance tous les tests en parallèle,
  environ une minute.
- `python tools/probe.py image.png` : une photo de l'app avec de fausses
  sessions. Regarder l'image avant de dire que c'est beau, dans les deux thèmes.
- Les fichiers du dépôt sont en fins de ligne CRLF dans la copie de travail.

**Pas encore essayé en vrai** (les tests utilisent de faux agents) :
- un super agent qui lance un sub agent, dont le résultat lui revient ;
- le résultat envoyé tout seul au chef ;
- les trois points et la réponse depuis la cartouche, avec une vraie question de
  Claude (texte, choix, autorisation) et d'Antigravity ;
- si les agents finissent bien par un court paragraphe qui se comprend seul.

**Questions laissées ouvertes** : renommer « Session libre » ? autoriser pour de bon un
script Blender précis ? Ne rien changer sans son accord.

**Idées proposées, pas choisies** : résumé au retour du joueur, aller à celui qui
attend, messages enregistrés, épingler une discussion, une couleur par projet.

## Reprendre sur un autre PC

```bash
cd <dossier du dépôt>
git switch main
git pull
cd rust
cargo test
cargo build --release
```

- L'exe est `rust/target/release/Ai-telier.exe`. **Ferme l'Ai-telier avant
  de recompiler**, sinon l'exe est verrouillé (`Accès refusé (os error 5)`).
- Il faut la chaîne Rust **MSVC** (Build Tools C++). Sur un PC dont la chaîne
  par défaut est GNU sans MinGW, la compilation échoue sur `dlltool.exe` :
  `rustup toolchain install stable-x86_64-pc-windows-msvc` puis, dans `rust/`,
  `rustup override set stable-x86_64-pc-windows-msvc`. Voir `INSTALL.md`.
- Le modèle local n'est plus imposé : onglet **Modèle → Changer de modèle**
  (fichier GGUF + llama-server, ou un nom Ollama). Chaque PC garde le sien.
- Photo de la fenêtre sans l'ouvrir à l'écran :
  `Ai-telier.exe --probe sortie.png 6`, avec `ATELIER_HOME=<dossier de test>`
  pour ne pas toucher aux vraies données. `ATELIER_PROBE_TAB`,
  `ATELIER_PROBE_SHELLS` et `ATELIER_PROBE_OPEN` (`shell`, `changes`,
  `linking`, `signing`, `blender`, `blender-view`, `new-task`) choisissent ce qui est
  ouvert. `blender-view` démarre le vrai Blender, sans fenêtre.
- Blender 5.2.3 LTS est installé dans `%LOCALAPPDATA%\Programs\Blender`
  (téléchargé sur blender.org, empreinte SHA-256 vérifiée). Sur un autre PC,
  l'installer au même endroit, ou indiquer son `blender.exe` dans la config
  (`"blender"`).

## Façon de travailler

- Une branche par fonctionnalité ; rien dans `main` sans l'accord du joueur ;
  rien n'est poussé sans son accord.
- Commits en anglais, à l'impératif, sans emoji, terminés par la ligne `Co-Authored-By`.
- L'interface et les messages au joueur sont en français, simples.
- `cargo test` doit passer (391 tests au 2026-12-20, plus 8 « vrais » essais
  ignorés par défaut : `cargo test --test real -- --ignored --nocapture`).
- Les tests ne lancent jamais le vrai Blender : leur config pointe vers
  `examples/fake_blender.rs`, ou vers un chemin qui n'existe pas. Après avoir
  changé un exemple, `cargo build --examples` (un `cargo test` filtré ne le
  recompile pas).
- Ne jamais partager un dossier de compilation (`CARGO_TARGET_DIR`) entre deux
  copies du dépôt : cargo croit alors à jour ce qui ne l'est pas, et les tests
  tournent sur l'autre version du code. En cas de doute : `touch src/*.rs`.
- Rien ne doit attendre git, Rojo, Studio ou le réseau pendant qu'une image de
  la fenêtre se dessine : on lit dans un fil à part et on affiche le dernier
  résultat (voir `read_links`, `projects_tab`). Le test
  `switching_tabs_quickly_never_holds_the_window` rend Rojo et Studio lents
  exprès et vérifie qu'aucune image ne dépasse 0,3 s.
- `LaMenace` dans le code et les tests = le jeu Roblox du joueur, pas du
  code mort.

## Le but

L'app a été codée vite et marchait, mais elle manquait de finition et
demandait de l'entretien le week-end. Le but est d'en faire une « vraie »
app : agréable à utiliser, qui ne fige pas, qu'on n'a pas à réparer soi-même,
et un jour installable sur un autre PC. Une revue (2026-11-09) a fixé
l'ordre : d'abord l'outillage et la saisie, puis le visuel, puis le confort
(relire et fusionner le travail des IA), et enfin ce qui en fait une app
distribuable.

## Ce qui a été fait, et pourquoi

Tout ce qui suit est dans `main`.

**Tests fiables** (`2ee9779`). Des tests échouaient au hasard : ils lisaient
le journal des faux programmes pendant qu'une ligne était à moitié écrite.
Ils ne lisent plus que les lignes finies. Sans ça, impossible de savoir si
un changement casse quelque chose.

**Saisie native** (`bc8ae00`). Avant, on tapait dans une barre à part, puis
le texte était envoyé à la session : on perdait l'autocomplétion, l'historique
et les menus de Claude Code. Maintenant on écrit directement dans la ligne de
la session. Le **+** (coller une image) et le **micro** sont dans une pastille
juste au-dessus de l'invite, pour rester à portée de main ; la dictée colle le
texte dans la ligne, sans l'envoyer, pour qu'on puisse le relire.

**Un vrai look** (`b0d0e97`). L'app ressemblait à un outil de debug : thème
sombre cohérent, polices Windows (Segoe, Cascadia), icônes Fluent, cartes
d'accueil quand rien n'est ouvert, erreurs dans une bulle, et la fenêtre
retient sa place et sa taille d'une fois sur l'autre.

**Choix du modèle local** (`6dcc6c4`). Un modèle précis (Ornith) était
écrit en dur, alors que chaque PC a le sien (Ternary Bonsai sur le fixe). On
indique maintenant son modèle dans l'onglet Modèle.

**Le petit i qui explique** (`c8bf57f`). Les pastilles « i » des cartes ne
disaient rien ; un clic déplie maintenant à quoi sert la carte.

**Chef et super agents au choix** (`4f84ace`). Le chef ne pouvait être
qu'Antigravity. Il peut être n'importe quelle session libre, Claude en
premier. L'IA des super agents se choisit aussi (Antigravity ou Claude
Code) ; sous Claude, un hook (`--mission-hook --claude`) applique les mêmes
règles qu'avec Antigravity : pas de push, de merge ni de commande
dangereuse, le reste passe par le chef.

**Menu de gauche repliable** (`56a8b02`, `002eb0c`). Pour laisser plus de
place aux sessions. Son bord ne fait plus croire qu'on peut le
redimensionner (le curseur le laissait penser), et il glisse quand on le
replie.

**Visualiseur de changements des tâches** (`54f0e8a`). Le bouton
« Changements » affichait un bloc de texte brut, et l'app figeait pendant
que git le calculait. Puis, pour garder le travail, il fallait fusionner à
la main. Maintenant : les fichiers à gauche, le diff en couleurs à droite,
lu à part (l'app ne fige plus), et deux boutons. **Fusionner dans
<branche>** enregistre ce qui ne l'était pas, fusionne, puis nettoie la
tâche. **Jeter** supprime tout. La fusion refuse sans rien toucher si le
dossier du projet est sur une autre branche, ou s'il y a un conflit : le
joueur ne doit jamais se retrouver avec une fusion à moitié faite.

**Le même visualiseur pour les agents locaux** (`3d3b59c`). Ils avaient encore l'ancien
texte brut, lu en figeant l'app. Ils ont maintenant la même fenêtre, pour
relire n'importe quel travail d'IA au même endroit. Un agent retient son
commit et sa branche de départ (`base`, `base_branch` dans `AgentSetup`), ce
qui évite de deviner d'où compter ses changements. Un agent lancé par le
joueur se fusionne comme une tâche ; celui d'une tâche reste en lecture
seule, parce que c'est cette tâche qui le relit et le fusionne (ses
consignes le disent). Pas de fusion pendant qu'il travaille.

**Nouvelle mission sans gel** (`3d3b59c`). La liste des branches était lue en figeant
la fenêtre. Elle est lue à part ; « Lancer » attend qu'elle arrive, pour
qu'une mission ne parte jamais d'une branche qu'on ne lui a pas donnée.

**Onglet Connexions** (`7a4ad06`, `affbc7a`). Ce que l'app relie, au même
endroit, avec un point vert quand c'est branché : Roblox Studio (une grande
carte suit Rojo, Studio puis le Connect du plugin), GitHub, et les comptes
Claude Code et Antigravity. « Se connecter » ouvre la connexion dans son
panneau, et une carte la suit jusqu'au bout. On peut la cacher dans une petite
bulle pendant qu'on se connecte.

**Blender relié** (`dd34815`). Pour les modèles 3D du jeu. Le module
[blender-mcp](https://github.com/ahujasid/blender-mcp) (MIT) est livré avec
l'app (`rust/assets/blender`), relu : il n'écoute que sur ce PC, l'envoi de
données et la recherche de mises à jour sont coupés. L'app l'installe sans
fenêtre et parle elle-même son protocole (JSON sur 127.0.0.1:9876) : ni Python
ni `uv` à installer. Toutes les sessions ont `blender_scene`, `blender_object`
et `blender_look` sans demander. `blender_run` (un script Python) demande
l'accord du joueur à chaque fois, parce qu'un script peut tout faire sur le PC.

**Panneau Blender** (`eee9612`, `3fc69cb`). Le joueur voulait Blender *dans*
l'app. Coller la vraie fenêtre de Blender dedans serait fragile (clavier,
clignotements). À la place, Blender tourne sans fenêtre
(`rust/assets/blender/atelier_view.py`, qui parle comme le module). L'app lui
demande des images de la scène (moteur Workbench, 20 à 40 ms) et les affiche
dans un panneau à côté des sessions. On glisse pour tourner autour, on zoome à
la molette. La scène est sauvée après chaque changement
(`~/.atelier/app/blender/scene.blend`). « Ouvrir dans Blender » la passe dans
la vraie fenêtre. Ce Blender s'arrête avec le panneau ou l'app, ou de
lui-même si l'app disparaît. Si Blender est fermé, le premier outil Blender
d'une session ouvre le panneau tout seul. Le chef d'orchestre fait les
objets, armes, décors et personnages en 3D dans Blender, sauf avis contraire
(`e2f519d`). Essayé en vrai par le joueur : une épée construite sous ses yeux.

**Regarder avant de sauvegarder** (branche `claude/look-before-saving`).
Le joueur trouvait des modèles incohérents : Claude ne regardait pas ce qu'il
faisait. `blender_look_around` rend le modèle de face, de côté, de dessus et
de trois quarts en une seule image. `blender_save_model` d'une session est
refusé tant que le modèle n'a pas été regardé (`blender_look` ou
`blender_look_around`) depuis son dernier changement : l'Atelier garde le
compte de changements vu en dernier (`api/blender/looked`). Le bouton du
joueur et la fenêtre de Blender (sans compte de changements) ne sont pas
retenus.

**Mise à jour depuis l'app** (branche `claude/update-button`). En bas des
Paramètres. L'app retrouve sa source au-dessus de son exe
(`rust/target/release/Ai-telier.exe`), regarde ce qu'il y a de nouveau sur
`origin/main`, puis avance `main` et relance `cargo build --release`.
L'exe en marche est renommé (`Ai-telier.old-*.exe`) pour laisser la place,
et remis si la compilation échoue. « Redémarrer » lance le nouvel exe avec
`--after <pid>` : il attend que l'ancien ait fermé (il tient le port).
Les nouveautés se comptent depuis le commit dont l'exe est issu
(`update::BUILT_FROM`, posé par `build.rs`), pas depuis la source : le 2026-12-28,
des fusions faites dans la source elle-même les cachaient.
Refuse si la source n'est pas sur `main`, a des fichiers modifiés ou des
commits pas encore sur GitHub. Le cargo vient de la config (`"cargo"`), sinon
de `~/.cargo/bin`, sinon du PATH.

**Version d'avant** (branche `claude/previous-version`). Une mise à jour réussie
garde l'exe d'avant à côté du nouveau (`Ai-telier.old-*.exe`, un seul ; si deux
mises à jour se suivent sans redémarrer, c'est celui qui tourne qui reste).
Paramètres → Mises à jour → « Revenir à la version d'avant » échange les deux
(`update::swap`) et redémarre ; refaire l'échange annule. Si l'app ne s'ouvre
plus : `Revenir a la version d'avant.cmd` à la racine, qui lance
`rust/tools/previous_version.ps1` (mêmes renommages, sans l'app ; demande avant de
fermer un Ai-telier ouvert). La source, elle, ne recule pas : la prochaine mise à
jour repart du dernier `main`. Un `cargo build --release` à la main ne garde rien.
**Mode esthétique** (branche `claude/aesthetic-mode`, éteint par défaut,
case dans Paramètres > Apparence). Une session Claude se montre comme un
chat ; le terminal tourne derrière (« Voir le terminal »). La conversation
est lue dans le fichier que Claude Code écrit
(`<home>/projects/<dossier>/<id>.jsonl`, `src/chat.rs`), en arrière-plan,
seulement ce qui est nouveau ; on n'en dessine que les 150 dernières lignes.
Les menus de Claude Code (liste numérotée avec ❯) sont lus sur l'écran du
terminal et deviennent des boutons qui tapent le numéro. Antigravity aussi
(branche `claude/antigravity-chat`) : il écrit chaque conversation dans
`~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl`
(une étape par ligne : `USER_INPUT`, `PLANNER_RESPONSE` avec ses
`tool_calls`, puis un `GENERIC` par réponse d'outil, dans l'ordre). L'id vient
de `history.jsonl` (un message envoyé par ligne, avec `workspace` et
`conversationId`) : le dernier pour le dossier de la session depuis son
lancement ; on n'en lit que la fin. Ses outils sont traduits en ceux de Claude
(`antigravity_tool`) pour s'afficher pareil. Une question que le chat ne sait
pas dessiner en boutons (`asks_the_player` sans menu) donne « Répondre dans le
terminal ».
Le joueur choisit pour qui (réglage `aesthetic_for` : `both` par défaut,
`claude` ou `antigravity`), dans une liste à côté de la case.
Micro et + à côté de la barre d'écriture du chat (branche
`claude/chat-dictation`) ; la dictée lancée depuis le chat va dans cette barre
(`toggle_dictation_for_window`, rien n'est tapé dans le terminal derrière). En
mode terminal, rien ne change : le texte arrive sur la ligne de la session,
pas envoyé.

**Commandes souvent demandées** (branche `claude/request-counter`). Chaque
demande `ask_chief` d'un super agent (Antigravity ou Claude) est comptée par
groupe dans `<data>/request_counts.json` : le programme et le mot suivant s'il
n'est pas une option (`cargo test`, `python tools/check.py` ;
`request_family`). Le groupe est toujours le début de la commande, donc une
règle faite de lui laisse passer toutes celles du groupe. À 10
(`OFTEN_ASKED`), un « ! N commande(s) souvent demandée(s) » orange apparaît
sous la barre de gauche ; il ouvre la liste, avec « Toujours autoriser » (la
même règle que la fenêtre « Toujours autorisé », mêmes refus) et « Ne plus
proposer ». Les commandes interdites ne sont pas comptées. Les sous-agents
Claude (`start_subagent`) n'ont pas ce garde : ils demandent dans leur propre
terminal, ce n'est pas compté.

**Onglets fluides** (`1194411`). Passer vite d'un onglet à l'autre figeait
la fenêtre jusqu'à 1,7 s : l'onglet Projets demandait à git, à la liste des
programmes (Studio) et à Rojo pendant qu'il dessinait, et Rojo arrêté met une
seconde à ne pas répondre. C'est lu à part, maintenant. Confirmé fluide par le
joueur.

**Fenêtre de Blender toujours reliée** (`5b8fe37`). Pendant que la fenêtre de
Blender s'ouvrait, une session pouvait relancer le Blender du panneau, qui
prenait le port ; le module de la fenêtre abandonne alors pour de bon, et la
carte attendait sans fin. Rien ne relance plus le Blender du panneau tant
qu'une fenêtre ouverte par l'Ai-telier tourne. Ce que dit la fenêtre va dans
`~/.atelier/app/blender/window.log`, et la carte dit quand elle a été fermée
avant d'être reliée. « Ouvrir dans Blender » confirmé par le joueur.

**Titres longs coupés proprement** (`e6a1e3a`). Un titre
trop long sortait de sa carte (liste « En cours », choix du « Chef »). Il est
coupé à la place qu'il a, avec « … », dans les listes, les listes de choix et les
boutons larges ; la souris posée dessus 1,2 s sans bouger le montre en entier, en
grand (`elide`, `whole_on_rest` dans `ui.rs`).

**Le chef range la liste** (`e6a1e3a`). La liste des sessions s'allongeait sans
fin. Le chef a `close_task` (ferme la session d'une mission ou d'un sub agent :
elle reste en pause, à reprendre) et `remove_task` (la retire pour de bon : sa
session et sa copie partent, sa branche reste avec ses commits ; refusé tant que
la copie a des changements non commités). Ses consignes lui disent de le faire
une fois le travail relu et rapporté au joueur.

**Le chef fusionne et envoie, à la demande** (branche `claude/tidy-sessions`). Ses
consignes disaient seulement que push et fusion sont refusés (c'était pour les
demandes des super agents). Il a maintenant `merge_task(id)` (comme le bouton
« Fusionner ») et `push_branch(project, branch)` (vers `origin`, sans jamais
ouvrir de fenêtre de mot de passe). Seulement quand le joueur le lui demande ; ces
deux outils demandent l'accord du joueur à chaque fois dans Claude Code.

**Dicter une consigne** (`4fe3393`). Un micro sous la zone de texte de
« Nouvelle tâche », « Nouvelle mission » et « Nouvel agent » : la même dictée
que dans les sessions (Whisper une fois fini), le texte s'ajoute après ce qui
est déjà écrit, sans rien lancer. « Lancer » attend la fin de la dictée ;
fermer la fenêtre arrête le micro.

**Nouvelle fenêtre** (`d5eab5d` à `6db63b4`). Une barre de côté avec les
lieux (Travail, Mes projets, Modèles 3D, Connexions, Modèle local,
Paramètres) et ce qui tourne. Les projets ont des catégories et une page
chacun, avec ses discussions ; les tâches reçoivent un titre court (Haiku).
Une bibliothèque des modèles 3D, une recherche rapide (Ctrl+K), un thème
clair doux, et la fenêtre rouvre là où on l'a laissée.

**Thème chaud et couleur au choix** (`fc871be` à `c945313`). Des lueurs qui
dérivent derrière les pages, les boutons principaux en néon sobre, le
contour de l'onglet ouvert qui suit ces lueurs. Orange par défaut, gris
chauds en sombre, gris cassé en clair. Paramètres > Apparence > « Couleur
principale » : huit familles (`theme::ACCENTS`), gardées dans
`settings.accent`.

**Les onglets d'un projet** (`93895da`). Sur la page d'un projet : Tests &
diagnostics, Commits (le journal de git, lisible, jour par jour), Docs (les
`.md` du projet, rendus), Métriques. Pour un jeu en plus : Carte du code
(les scripts Luau et leurs `require`, en ville, voir plus bas), Miniatures, Animations et Écrans (`art/miniatures`,
`art/animations`, `art/ecrans` ; les consignes des agents disent où les
ranger). Tout est lu en arrière-plan (`insights.rs`, `ui/insight.rs`).

**Sessions libres gardées** (`8a7a009`). Une session libre a un nom
(« Session libre N », à renommer d'un clic droit) et sa propre conversation,
dans `free_sessions.json`. Fermer son onglet la met en pause ; la barre de
côté liste celles en pause, un clic la reprend. Claude la reprend par son id
(`--session-id`, puis `--resume` une fois la conversation écrite) ;
Antigravity a un dossier par session et n'y passe `--continue` que si son
historique (`~/.gemini/antigravity-cli/history.jsonl`) y a un message.

**Autorisations des super agents** (branche `claude/agent-permissions`). Le
joueur validait chaque jour des dizaines de commandes.
- La garde (`antigravity::runs_alone`) lit les guillemets : un message de
  commit sur plusieurs lignes passe, et après une commande permise, des
  filtres qui ne font que lire (`| tail`, `| grep`, `2>&1`…). `$`, les
  accents graves et une guillemet après `\` restent refusés partout.
- Le script de tests passe avec ou sans `./` (`bash tools/test.sh` était
  demandé ~25 fois par jour à cause de ça).
- « Toujours autoriser » : une liste par projet (`always_allow`), modifiable
  seulement depuis la fenêtre (fenêtre « Demandes des super agents », ou le
  bouton « Commandes toujours autorisées » de la page du projet). Refusé :
  ce qui est interdit aux missions, une ligne qui en enchaîne une autre, un
  programme seul ou une façon de lancer n'importe quel code (`python -c`).
  Les missions en cours la prennent aussitôt.
- `run_python` et `run_blender` (outils des missions) : le code tourne au
  niveau d'intégrité Windows « bas » (`confined.rs`) ; il lit comme le
  joueur mais n'écrit que dans `art/3d` (de la copie et du projet, marqués
  « bas » par `icacls`), sans les autres handles de l'app, et s'arrête au
  bout de 5 minutes avec ce qu'il a lancé. Case par projet, décochée au
  départ. Vrai Python et vrai Blender vérifiés :
  `cargo test --test real the_real_python -- --ignored`.
- Demandes des super agents gardées : `data/requests.json` (les 200 plus
  récentes), écrit à chaque changement. Au démarrage, une demande encore
  en attente ou en cours devient « sans suite » (`lapsed`, avec la raison) :
  son agent s'est arrêté avec l'app, elle ne peut plus être lancée, et une
  même commande redemandée est une nouvelle question. Sonde :
  `ATELIER_PROBE_OPEN=requests`.
- Carte du code en ville (`ui/city.rs`) : un immeuble par script qui n'est pas
  un test. Haut : script long ; large : très utilisé ; lampe verte : il a ses
  tests ; tour ronde : StarterPlayer. `insights::layout` rapproche les scripts
  liés et ceux d'un même sujet (`subject`, le premier mot du nom), puis
  `Plan::new` donne à chacun le pâté de maisons libre le plus proche. Nuit en
  thème sombre, jour en thème clair. Tout est un seul `Mesh` sur une petite
  image (`atlas`). La ville vit seule (60 images par seconde) sauf fond animé
  coupé ou finition Performance : là, rien n'est redessiné sans geste.
  Sondes : `CODE=C:/Dev/LaMenace`, `ATELIER_PROBE_TURN="1.2,0.5,2.6"`,
  `ATELIER_PROBE_MAP_SEARCH`, `ATELIER_PROBE_MAP_CHOSEN=Arena`.
- Easter egg : « tue-les » puis Entrée dans la recherche de la carte ouvre
  `ui/sieste.html` (embarquée dans l'exe, `__DATA__` remplacé par les scripts
  du projet, écrite dans `data/sieste/`) dans le panneau des maquettes, en
  grand ; la fermer ramène à la carte. Gore de dessin animé, avec un écran
  « interdit aux moins de 18 ans » avant.
- `script_symbol` dessine le type d'un script sur sa fiche. Un module nommé
  `…Tests`, `…Test` ou `…Spec` est un test (LaMenace : 106). Un `init` à la
  racine d'un dossier Rojo porte le nom de ce dossier.
- Plus de `--add-dir` pour les sessions Claude (2026-11-20) : Claude Code
  demandait à chaque démarrage de faire confiance au dossier des images.
  Les images jointes à une tâche sont copiées dans sa copie
  (`.agents/screens`, hors de git) et la tâche les nomme là. Une image
  collée dans une session Claude reste dans `.atelier\images` : Claude Code
  prend le chemin collé comme l'image elle-même, et un chef peut la passer
  à une mission (qui n'accepte que ce dossier-là).
- Ménage et mémoire (2026-11-20) : au démarrage, `sweep_leftovers` retire
  les fichiers d'une tâche qui n'existe plus (`policies`, `mcp`, `prompts`,
  noms de tâche seulement) ; supprimer une tâche emporte ses règles. Les
  lectures des onglets d'un projet sont partagées (`Arc`) au lieu d'être
  copiées à chaque image. Les images d'art sont réduites à 1024 px au plus,
  leurs pixels quittent la mémoire une fois sur la carte graphique, 64
  images gardées au plus. Le halo des points de la carte est une petite
  image dessinée une fois par point (au lieu de trois cercles) : environ
  10 Mo de moins sur la carte. Recherche sur la carte : les scripts trouvés
  brillent 10 % de plus, les autres 10 % de moins (`search_shine`).
- Processeur au repos : l'aurore se redessine environ 30 fois par seconde (egui
  retire 1/60 s de toute attente), le logo de la page vide environ 100 fois,
  et plus du tout quand la fenêtre n'est pas devant ou est réduite
  (`Atelier::front`, mis à jour à chaque image). Les nouvelles des sessions
  (`wake`) sont dessinées environ 30 fois par seconde devant, 7 derrière.
  `nvidia-smi` toutes les 10 s. Pour mesurer : une sonde écrit
  `<image>.frames` (le nombre d'images et ce qui les a demandées) ;
  `ATELIER_PROBE_AWAKE=1` la fait se croire devant. Page Paramètres, 15 s,
  en release : 8 % d'un cœur avant, 4 % devant, 3 % derrière.

## À vérifier en vrai (les tests ne le couvrent pas)

- Une mission avec **IA : Claude Code** : une commande non autorisée doit
  partir vers le chef (le hook n'a été testé que contre la documentation de
  Claude Code).
- La dictée avec un vrai micro, et une vraie session Claude ; et dans la
  fenêtre « Nouvelle tâche ».
- **Fusionner** sur un vrai projet (fins de ligne CRLF, gros diff).
- L'onglet **Connexions** et la carte « Connexion de … à Studio » avec un vrai
  Rojo et un vrai Studio (les tests utilisent des faux). GitHub est vérifié par
  `git ls-remote`, sans jamais ouvrir de fenêtre de mot de passe.
- **Blender** : la fenêtre reliée et le panneau ont marché en vrai le
  2026-11-11. Restent à essayer :
  - le sens de rotation au glisser, à régler selon le goût du joueur ;
  - un export FBX importé dans Roblox Studio.

  Couverts par `cargo test --test real the_real_blender -- --ignored`.

- Une vraie mission qui se sert de `run_blender` sur un modèle de
  `art/3d`, et le dialogue « Toujours autoriser » sur une vraie demande.
- Reprendre une session libre Antigravity : le dossier propre à chaque
  session peut demander une autorisation au joueur la première fois.

## La roulette (`ui/roulette.rs`)

Choix du joueur (maquette : `C:\Dev\maquettes\atelier-carrousel.html`,
inspirée de T3 Code) : réglage `layout`, `roulette` par défaut ou `grid`
(les tuiles d'avant), changé à droite de « En cours » ou dans les
Paramètres.

- Seule la session du milieu est la vraie ; celles de derrière sont des
  dessins (dernières lignes du chat ou du terminal), réduits avec
  `transform_range`. Pendant le glissement, seule l'image du milieu bouge :
  sa taille ne change pas, donc le programme n'est pas redimensionné.
- Tourner : flèches, médaillons, clic sur une carte, molette sur les
  médaillons, Ctrl+Tab et Ctrl+Maj+Tab, ← et → si rien n'a le clavier.
- En mode esthétique, une seule barre d'écriture en bas (`bar_to`). Avec un
  agent au milieu elle écrit à cet agent, sans passer par son chef (qui
  dépenserait du quota à répéter) ; « À : » permet d'écrire plutôt au chef. Le bord de la barre devient arc-en-ciel.
- Côte à côte : le bouton en haut à droite de la carte du milieu garde une
  deuxième session à côté (`aside`), vraie elle aussi ; les autres tournent
  toujours à la première place. Le bord entre les deux se glisse. La barre
  écrit à la carte entourée, la dernière cliquée (jamais Blender). Rien
  n'est gardé d'un démarrage à l'autre. `ATELIER_PROBE_ASIDE=1` pour le voir.
- Images (`ui/pictures.rs`) : collées ou déposées dans un chat, elles
  attendent en vignettes au-dessus de la ligne et partent avec le message
  (`send_with_images` laisse à Claude Code le temps de les joindre, vérifié
  avec le vrai : `a_picture_and_its_words_reach_the_real_claude_together`).
  La conversation les montre : lues dans le fichier de Claude Code, ou dans
  `.agents/screens` pour Antigravity. `ATELIER_PROBE_PASTED=image.png` en
  met une dans la ligne d'un `--probe`.
- Page d'un projet, liste des discussions : un crayon (`rename_task`, le nom
  donné à la main n'est plus remplacé par le titre automatique) et une
  corbeille (`Dialog::DeleteTask`) au bout de chaque ligne. Supprimer garde la
  branche, sauf si la case est cochée, et prévient des fichiers sans commit.
- Terminer une discussion (coche cerclée en haut d'elle, à côté de « ··· », en
  roulette et en grille (`finish_button`) ; coche au bout de sa ligne, ou clic droit dans la
  barre) ferme sa session et la range sous la barre « Archives » de son projet
  (`finished`, l'heure) ; rien n'est effacé. Rouverte, elle revient parmi les
  autres le temps qu'elle tourne. Les sessions libres terminées ont leur
  « Archives » dans la barre de gauche. `ATELIER_PROBE_OPEN=finished`.
- Voir sans ouvrir de fenêtre : `ATELIER_PROBE_SESSIONS="claude,mission:Titre"`
  et `ATELIER_PROBE_MIDDLE=1` avec `--probe`.
- Ensuite, vu chez T3 Code : réveiller le chef tout seul quand un agent
  finit, puis parler aux programmes par une vraie liaison (SDK de Claude,
  `agy acp`) plutôt que par le terminal.
- Barre de gauche : fond noir, une boîte par groupe (`block`), un filet de
  lumière qui descend à droite (`theme::light_line`) et « Nouvelle tâche » aux
  couleurs mouvantes (`Look::Living`). Le joueur ne veut pas de fond coloré ici.
- Tout ce qui bouge passe par `App::drift` : arrêté par « Fond animé », en
  attente quand la fenêtre n'est pas devant.
- Au lancement, le logo recule, tourne et on passe dans sa découpe de droite
  (`ui/opening.rs`, dessiné d'après ses mesures). Un clic ou Échap le saute ;
  « Fond animé » coupé : pas de logo. Une image fixe : `ATELIER_PROBE_OPENING=1.4`.
- Ce qui se déplie dans la barre de gauche glisse (`slide`, `slid`).
- Sub agents et missions écrivent en style télégraphique (`assets/short.md`,
  ajouté à leurs consignes), pour dépenser moins ; le chef remet leurs rapports
  en français clair pour le joueur. Les tâches et le chef écrivent normalement.

## À faire, demandé par le joueur (pas encore commencé)

1. **Ajouter Codex** (l'IA de code d'OpenAI), noté le 2026-12-17 : un
   troisième programme à côté de Claude Code et d'Antigravity. À prévoir :
   compte et connexion, sessions libres et tâches, outils de l'Atelier
   (MCP), consommation, choix du modèle, mode esthétique (lire ses
   conversations), logo dans la roulette. Le joueur
   aura ChatGPT Plus et voit surtout : se connecter à Codex et y accéder
   dans un terminal. À commencer par là. Reste à demander : son accord pour
   installer le programme en ligne de commande, et si Codex peut être chef
   d'orchestre ou seulement agent.
2. ~~Bouton « Lancer Rojo »~~ : fait le 2026-12-25, sous le nom du projet dans le
   menu, donc à portée depuis chaque discussion.

## Idées pour la suite (non commencées)

1. Raccourcis clavier / palette de commandes : aller plus vite sans souris.
2. Plus de chemins écrits en dur (`C:\Dev\tools-ext`, `C:\Dev\Atelier`…) :
   un assistant au premier lancement. Indispensable pour l'installer
   ailleurs.
3. Versions compilées automatiquement (CI) et un installeur : ne plus
   compiler à la main.
4. Dictée en direct, en réglage à activer : les mots s'affichaient pendant
   qu'on parlait, mais Whisper tournait sans arrêt sur la carte graphique.
   Retirée le 2026-11-10 (le texte arrive à la fin) ; le code est dans
   l'historique de git (`dictation_preview`, `transcribe_quickly`).
5. Ménage des branches distantes déjà fusionnées ou abandonnées :
   `claude/chief-subagents-2`, `claude/model-on-demand`, `claude/rust-native`,
   `claude/blender`, `claude/blender-view` (demander avant de supprimer).
6. Fait le 2026-11-20 : l'ancienne version Python est retirée du dépôt
   (dans l'historique de git). Reste `mcp_server.py` : le `.mcp.json` du
   dépôt s'en sert (il parle à l'API de l'app sur 7878, Rust compris) ; les
   réglages MCP ne se changent qu'avec le joueur.

- Découper `ui.rs` et `atelier.rs` (plusieurs milliers de lignes chacun)
  par thème : rien ne change pour le joueur, mais chaque session lit moins
  de code. Gardé pour plus tard (2026-11-20), à faire si les sessions sur
  l'Ai-telier deviennent lentes ou chères.
- Historique des terminaux : 5 000 lignes par session (`SCROLLBACK`), le
  joueur veut les garder (2026-11-20). Si la mémoire de l'app explose un
  jour, afficher plutôt un message qui propose de passer à une nouvelle
  conversation. Une session Claude Code coûte déjà environ 100 Mo hors de
  l'app : le gros de la mémoire est là, pas dans l'Ai-telier.

## Résultats des agents, barre d'écriture et effets (2026-12-19)

- Résultat envoyé au chef (`Atelier::pass_on_results`, lu toutes les 2 s) :
  quand une mission ou un sub agent finit de répondre à son chef, ses derniers
  mots partent dans la session du chef. Pas s'il vient d'appeler `tell_chief`,
  ni s'il répondait au joueur. Ce qui est déjà parti est noté dans la tâche
  (`heard`). Rien n'est écrit à un chef arrêté sur une question : l'Entrée y
  répondrait ; le message attend.
- `flash` (réglage, allumé par défaut) : l'icône qui clignote dans la barre de
  Windows. `drafts.json` : les messages pas encore envoyés, par tâche ou
  session libre (pas les images). Flèche du haut dans une ligne vide : les
  messages envoyés avant, relus dans la conversation.
- Chat : copier (`copy_beside`, `code_block`), Ctrl+F (`Find`, sans accents ni
  majuscules, le plus récent d'abord). `ATELIER_PROBE_FIND=mots`.
- Effets choisis par le joueur sur maquettes : bord entier des cartes
  (`living_state`, `ATELIER_PROBE_LIFE=working,asking,done`), messages qui
  viennent de leur côté, page qui monte en fondu (`PAGE_RISE`), logo qui tourne
  et flotte sur la page vide. « Fond animé » éteint : rien ne bouge.
- Page vide : les trois dernières discussions (`used`) avec leur projet et son
  dossier ; la copie et la branche au survol.
- Tout ce qui bouge tout seul suit `Clock` (`src/ui.rs`), pas l'heure d'egui :
  elle s'arrête quand la fenêtre n'est pas devant et repart de là. L'éclat vert
  d'une session finie entre-temps reste allumé et s'éteint au retour.

## L'équipe : qui lance qui, et la vue Équipe (2026-12-19)

- Les noms, les mêmes partout dans l'app : **chef d'orchestre** (lance des super
  agents et des sub agents), **super agent** (lance ses propres sub agents ; dans
  le code et les outils : `mission`), **sub agent** (n'en lance aucun), **agent
  local** (le modèle de la carte graphique). « Mission » ne s'affiche plus.
- Un super agent a `mcp::SUPER_TOOLS`, pour les tâches dont il est le `parent`
  et aucune autre (vérifié dans `Mcp::run_tool`). Trois sub agents au travail à
  la fois (`SUBAGENTS_OF_ONE`). Chaque lancement est demandé au joueur : il
  dépense le forfait Claude. Le sub agent part de la branche du super agent, et
  `merge_task` le fusionne dans cette branche, dans la copie du super agent.
- Messages et résultats d'un agent vont à qui l'a lancé tant qu'il tourne, sinon
  au chef (`Atelier::leader`) : son `parent` (un super agent) ou `asked_by` (la
  discussion qui l'a demandé, chef ou non ; 2026-12-25). Avant, tout allait au
  chef. Une session libre se nomme à ses outils par `ATELIER_SESSION`.
- `start_subagent` prend un `model` (`CLAUDE_MODELS`), gardé dans la tâche ; sans
  lui, le modèle des réglages. Le résultat d'un super agent attend la fin
  de ses sub agents.
- Tokens : `Conversation::tokens`, relus toutes les 2 s (`read_spent`) dans
  `spent` de chaque session. Claude Code écrit une réponse sur plusieurs lignes
  avec le même total : comptée une fois par `message.id`. Les relus du cache
  sont à part. Les sessions en pause ne sont pas comptées.
- `src/ui/team.rs` : troisième vue, pas gardée au redémarrage (`App::team`).
  Toute demande d'ouvrir une session (`reveal`) la quitte. Les liens passent sous
  les cartes, la lueur des boules est redessinée par-dessus. Sonde :
  `ATELIER_PROBE_TEAM=1`, et dans `ATELIER_PROBE_SESSIONS` `under:titre` pour un
  sub agent du dernier super agent, `own:titre` pour un de la dernière session libre.

## Changer d'équipe (2026-12-28)

- Une équipe = une session que personne ne dirige, et ceux sous elle. Chacune a
  son propre chef, pour sa fonctionnalité (dit par le joueur) : montrer une autre
  équipe ne change pas `Atelier::chief`.
- Une seule en grand, à l'échelle qui la montre entière (`fit`, 0,35 à 1,2).
  Les autres dans la barre du bas, un point de couleur par membre. Choisi par le joueur sur
  `docs/maquettes/equipes.html` (n° 3). Un clic échange les places (`Teams::order`).
- L'animation (`Switch`) : l'ancienne rentre dans la barre, la fiche du chef vient, puis
  chaque lien pousse et fait apparaître son agent. Rien sans le fond animé. Sonde :
  `ATELIER_PROBE_SWITCH=0,0.5` (place dans la barre, moment en secondes).
- Un terminal est aussi dans la barre ; un clic l'ouvre.
- Le voile derrière une fiche va jusqu'en haut de la fenêtre.

## Lire et répondre depuis l'équipe (2026-12-20)

- **Trois points jaunes** en haut à droite d'une cartouche : l'agent a une
  question pour le joueur. Soit un menu ou une autorisation à l'écran, soit un
  dernier message qui finit sur une question (`chat::ends_on_a_question`). La
  question d'un agent à son chef n'en fait pas partie (`LastWords::for_chief`).
  « A fini » n'a pas de signe en plus du contour vert.
- **Un clic avance la cartouche** au milieu (`src/ui/forward.rs`) : la fin du
  dernier message (`chat::closing`, environ 480 signes, paragraphes entiers), les choix
  d'un menu en boutons, la même ligne d'écriture que la discussion (le brouillon
  est partagé), et « Voir toute la discussion ». Échap, la croix ou un clic à
  côté la referment.
- Écrire pendant qu'un menu est ouvert : Échap ferme le menu, et le message part
  une fois qu'il est fermé (`answer_after_menu`). Au bout de 4 s, il reste dans sa ligne.
- `Terminal::last_words` est rempli par `read_spent`, toutes les 2 s. Les
  consignes (`chief.md`, `short.md`) demandent un dernier paragraphe qui se
  comprend seul. Sonde : `ATELIER_PROBE_FORWARD=0`.

## Trait d'avancement (2026-12-20)

Le joueur n'est pas sûr de l'aimer en vrai : il est fait pour se retirer.

- **L'éteindre** : Paramètres > Apparence > « Trait d'avancement » (réglage
  `progress`, allumé par défaut). Plus rien n'est dessiné, et les nouvelles
  sessions ne reçoivent plus la consigne de tenir leurs étapes.
- **Le retirer du code** : `git revert` du commit « Show how far each session is
  on a thin line ». Il ne contient que ça. Le dessin est dans
  `src/ui/progress.rs`, la lecture des étapes dans `src/steps.rs`.
- Le trait se remplit avec les étapes que l'agent coche lui-même. Antigravity le
  fait avec `update_steps`. Claude Code n'en tenait jamais (aucune sur 400
  conversations) : il a l'outil `show_steps` de l'Atelier, qui ne fait rien
  d'autre que laisser la liste dans la conversation, et `assets/steps.md`. Sans
  liste, pas de trait : on n'invente pas de pourcentage.
- Équipe et roulette : à la place du trait gris de la carte. Grille : une ligne
  en plus entre les boutons et la discussion (choix du joueur).
- Bleu : l'ombre va jusqu'au point, seulement quand la session travaille. Vert,
  tout fini : elle parcourt tout le trait, plus lentement. Le trait reste fin,
  seule l'ombre bouge (`theme::halo`). « Fond animé » éteint : rien ne bouge.
- Une liste finie s'efface au message suivant.
- Pas encore essayé avec un vrai Claude : s'il tient bien sa liste.

## Modes Verre et Performance (2026-12-25)

Demandé par le joueur : une interface « un peu Apple », un mode Liquid Glass,
et un mode Performance qui retire tout le superflu. Maquette validée par lui :
`docs/maquettes/verre.html`. Fusionné le 2026-12-25
(branche `claude/glass`).

**Réglages** (Paramètres, Apparence) : `finish` = `usual`, `glass`, `performance` ;
avec le verre, `medals` = `free` (icônes comme avant) ou `bar` (dans une barre),
et `overlap` = `on`/`off` (la discussion passe derrière les commandes ; tant
qu'il n'a rien choisi : oui avec la barre, non sinon). Le style actuel est celui
de départ et ne change pas.

**Verre** (`glass.rs`). Un `PaintCallback` copie ce qui est déjà dessiné dessous,
puis un shader le floute, tord les bords et ajoute reflet et ombre. Si la carte
graphique ne peut pas, `FAILED` donne un fond uni. Verre sur les commandes
seulement : menu, choix de la vue, icônes, flèches, ligne d'écriture. Le fond
animé est peint une fois sous toute la fenêtre (`App::draw`).
- La carte passe derrière les commandes (`goes_under`) seulement pour un chat ;
  jamais pour un terminal. Une question s'ouvre par-dessus (voir « Une question ouvre la ligne d'écriture »).
- Les tests n'exécutent pas les `PaintCallback` : le verre se vérifie en photo.

**Performance**. Tout passe par `theme::is_plain()`, `theme::lasts()`,
`theme::shadow()` et `App::moving()` : une animation nouvelle doit s'en servir,
et `busy(ui)` remplace `ui.spinner()`, qui redemande une image sans arrêt.

**Tous les styles** (depuis `claude/same-places`) : Équipe/Roulette/Grille en haut à droite, Connexions, Modèle local
et Paramètres en bas avec les jauges, actions d'une session dans « ··· ».

**Coût mesuré** (version de test, cinq sessions, 60 images par seconde environ) :
actuel 39 % d'un cœur et 1,7 % de la carte graphique ; verre 43 % et 4,5 % ;
performance 5 % et 0,1 %, avec 75 images dessinées en 14 s au lieu de 800.

**Pas fait** : en grille, la ligne d'écriture reste comme avant ; la discussion ne passe pas sous
le haut de sa carte.

`tools/probe.py` a de quoi photographier tout cela : `FI`, `MED`, `OV`, `SIDE`, `LONG`.

## Bouton « Mettre à jour Claude Code » (2026-12-25)

Paramètres, carte Claude Code, comme celui d'Antigravity : lance `claude update`
et dit en français ce qui en sort (`claude_info::update`). Seulement au clic,
jamais tout seul. Fusionné le 2026-12-25 (branche
`claude/update-claude`). Les nouveaux noms de modèles restent à écrire dans `CLAUDE_MODELS`.

## Opus 5.6 (2026-12-24)

Claude Code mis à jour sur ce PC, de 2.1.353 à 2.1.358. Vérifié avec une vraie
question : `opus` répond avec `claude-opus-5-6`, `sonnet` avec `claude-sonnet-5-6`.
`CLAUDE_MODELS` (`atelier.rs`) affiche ces noms, sur la branche
`claude/opus-5-6` : un commit, repris dans `claude/glass`,
fusionné le 2026-12-25.
Fable 5.2 existe aussi ; la liste en est à `claude-fable-5-1`, pas changé.

## Accueil, réglages par sujets, jeu Roblox (2026-12-25)

Demandé par le joueur, maquette validée : `docs/maquettes/reglages.html` (bas du
menu en version A, les anneaux). Branche `claude/settings-rework`.

- **Accueil** : `Tab::Home`, page `App::welcome`. Rien à montrer : quatre grandes
  cartes ; sinon `App::home`, avec les sessions ouvertes (« Y aller ») puis les
  dernières discussions (« Reprendre »).
- **Paramètres** (`ui/settings.rs`) : des tuiles (`SUBJECTS`), et chaque sujet en
  panneaux (`Panel`), sur une à trois colonnes selon la place (`in_columns`). Le
  sujet ouvert est dans `project_open`, comme un projet : retour et Échap marchent.
  Un réglage nouveau va dans un panneau, avec `switch`, `segments` ou `previews`.
- **Bas du menu** : les forfaits (`plans_foot`, voir « Forfaits en bas du menu »)
  puis rangée d'icônes (`dock`).
- **Boutons** : `push`, `push_as`, `push_if`, `tiny`, `tick` au lieu de
  `ui.button`, `ui.small_button` et `ui.checkbox`. Ils restent ceux d'egui dans
  le style Classique et dans les menus, et prennent la forme de pilule ailleurs.
- **Jeu Roblox** : interrupteur sur la page du projet (`set_project_roblox`, qui
  garde une commande `serve` personnelle dans `serve_before`). Rojo se lance et
  s'arrête là et sous le nom du projet dans le menu (`rojo_line`). Un Rojo qui
  s'arrête seul est dit avec sa dernière ligne (`rojo_gone`). L'arrêt passe par
  `taskkill /T` : le `rojo.exe` de Rokit lance le vrai Rojo, qui restait sinon.
- **Menu replié** : il se réduit en diagonale vers la bulle, et le survol en suit
  la forme. La lumière de la barre d'écriture tourne toujours, en 8 s.

Photos : `ATELIER_PROBE_TAB=home|project|settings`, `ATELIER_PROBE_SUBJECT=look`…,
`ATELIER_PROBE_FOLD=0.6`, `GAME=0` pour un projet qui n'est pas un jeu.

## Verre partout, Accueil menu replié (2026-12-25)

Demandé par le joueur : « si je mets le mode liquid glace, faut qu'il soit de
partout ». Branche `claude/glass-everywhere`.

- `glass::slab` pour une carte peinte, `Frame::…glazed(ui, …)` pour un cadre :
  du verre en Verre, comme avant sinon. Une nouvelle carte passe par là.
- `theme::button_box`, `full_box`, `neon_box`, `living_box` sont en verre d'eux-mêmes.
- Fenêtres, menus et listes : `glass::glaze_overlays`, en fin d'image, remplace
  les cadres peints avec la couleur `theme::CARD()` au-dessus de la page.
- **Dans une session, pas de verre pour le fond ni les bulles** (corrigé par le
  joueur, qui a renvoyé la maquette) : carte et bulles unies, lignes d'outils en
  simple texte. Le verre est ce qui flotte dessus : le bandeau du haut
  (`glass::band`, `App::banded`, et `terminal_panel` en grille), la barre, les
  icônes. La conversation défile dessous. Les fiches de l'Équipe sont unies aussi.
- `App::home_button` : Accueil dans la bulle du menu replié.
- `glass::ground` : une seule copie du fond, partagée par les cartes posées
  dessus ; une carte sur un autre verre garde la sienne.
- Coût, mesuré ensemble : accueil 67 % d'un cœur en Verre, 64 % en Classique (c'est
  le logo qui flotte, pas le verre) ; carte graphique 12 à 14 % contre 8 %.
  Page d'un projet : 17 à 19 % d'un cœur, 3 % de carte graphique.
- **À trouver** : le joueur voit parfois le contour d'une fenêtre, un dixième de
  seconde. Voir « Animations interruptibles » : une cause trouvée dans l'app, à
  confirmer par lui.

## Accueil et page Projet regroupés (2026-12-25)

Maquette `docs/maquettes/accueil-projet.html`. Le joueur n'a gardé que ces deux
écrans : la Grille, Apparence et les tailles de texte communes, proposées en même
temps, sont écartées. **Le menu de gauche ne change pas.**

- `ui/home.rs` : ce qui attend une réponse d'abord (`asking_card`, avec la question
  tirée du dernier message par `question_in`, ou du menu de Claude Code), puis « En
  cours » en cartes avec le trait d'avancement, puis « En pause » en lignes fines
  (les trois dernières, le nombre total est dit). L'état vient de `App::members`,
  comme la vue Équipe : les deux disent toujours la même chose.
- `ui/pages.rs` : `project_page` a sa tête sur une ligne ; les discussions sont en
  deux panneaux (`Placed::Grouped`), les archives gardent leur arbre
  (`Placed::Filed`). Terminer, renommer et supprimer ne se dessinent qu'au survol
  (`row_tool_if`) mais gardent leur nom pour un lecteur d'écran. Le chemin du
  dossier se lit en survolant le nom, la branche dans les archives.
- `ui/settings.rs` : `project_panels` est une seule ligne (Jeu Roblox, Rojo).

## Agrandie, la fenêtre n'a plus de barre de titre (2026-12-25)

`ui/window_bar.rs`. Agrandie, la barre de Windows part (`Decorations(false)`) ; le
pointeur gardé tout en haut fait descendre celle de l'app (réduire, restaurer,
fermer, double-clic ou glisser pour restaurer). En fenêtre normale, celle de Windows revient.

- La barre des tâches du joueur se cache toute seule : `system::keep_taskbar_reachable`
  pose `NonRudeHWND` sur la fenêtre, sinon Windows la prend pour un jeu en plein écran
  et la barre des tâches ne remonte plus.
- `main.rs` n'ouvre jamais la fenêtre sans décorations : la taille retenue rétrécirait
  à chaque démarrage.
- `python tools/window_check.py out.png` ouvre la vraie fenêtre agrandie sur un bureau
  Windows à part, invisible pour le joueur ; `RESTORE=4` la restaure ensuite.
  `ATELIER_PROBE_BAR=1` montre la barre sur la photo.

## Signes d'état, gris lisibles, taille du texte (2026-12-25)

Trois points tirés du guide d'Apple, validés sur maquette. **Pour le visuel, le joueur
veut qu'on s'inspire d'Apple seulement**, pas des autres guides (Fluent, Carbon…).

- `ui/sign.rs` : un signe par état (`Sign`), sur l'Accueil, la page Projet, et depuis le
  2026-12-28 le menu de gauche, la roulette et la grille (voir la fin du fichier). Bulle à trois points : question. Cercle ouvert
  qui tourne : travaille. Coche : a fini. Triangle : erreur (agents locaux). Deux barres :
  en pause. Rond : ouverte, sans rien faire. `becoming` dessine les passages : chaque
  signe a les mêmes morceaux (`Parts`) et se déforme en n'importe quel autre ; travail vers
  fini et fini vers travail ont chacun le leur. Sans mouvement en style Performance.
  Les 30 passages sur une planche : `ATELIER_PROBE_SIGNS=1`.
  Une photo d'un instant : `ATELIER_PROBE_SIGN=done,works,0.45`.
- `team::asks_in_words` : une question dans les derniers mots compte aussi sur la page
  Projet, comme sur l'Accueil.
- `theme::WEAK` : au moins 4,5 de contraste sur tous les fonds unis (un test le vérifie).
- Réglage `text_size` (100 à 200), Paramètres, Apparence, ou Ctrl et +, -, 0 :
  `keep_text_size` agrandit toute l'app (`set_zoom_factor`), menu compris, et s'arrête où
  elle ne tiendrait plus (`SMALLEST`). La place de la fenêtre est retenue sans l'agrandissement.
  Dans une photo : `TEXT=140 python tools/probe.py out.png`.

## Animations interruptibles, champs centrés, bulles éclair (2026-12-25)

- `ui/sign.rs` : un signe qui change en route n'attend plus. Retour au signe
  quitté : l'animation repart en arrière ; vers un troisième : elle part de ce qui
  est dessiné (`Shown::held`, un `Drawn`). Test : toutes les suites de trois signes.
- `theme::spring` : un ressort sans rebond, pour le menu replié et la carte sous la
  barre. `animate_bool_with_time_and_easing` saute quand on change d'avis en route
  si sa courbe n'est pas symétrique (`cubic_out`) : prendre `spring` à la place.
- Toute zone de saisie passe par `theme::field` (une ligne) ou `theme::text_area`.
- `in_columns` : un texte dans `ui.horizontal` doit être en `.wrap()`, sinon il
  élargit son panneau sous le voisin (la mise à jour de l'app le faisait).
- Bulles éclair : egui ouvre aussitôt la bulle du bouton suivant pendant 0,2 s après
  une première (`tooltip_grace_time`), d'où de petites fenêtres qui clignotent
  quand la souris passe. Mis à 0. Vérifié aussi, sur un bureau à part : `agy -p
  /usage`, `agy update`, `claude auth status` et `nvidia-smi` n'ouvrent aucune
  fenêtre. Pas vérifié : les sessions Claude avec ses MCP et ses hooks à lui.
  L'autre cause était à l'ouverture de l'app : voir la fin du fichier.
- Photo : `ATELIER_PROBE_OPEN=updating` montre la mise à jour en cours.

## Tableaux et liens dans le chat, ouverture sans saut (2026-12-25)

Maquette faite dans le chat et validée par le joueur.

- `ui/written.rs` : une ligne écrite par un agent (`runs` : gras, code, liens) et ses
  tableaux (`table`). `chat::markdown` reçoit le dossier de la session, d'où les
  fichiers sont cherchés. Les nombres vont à droite ; un tableau trop large passe
  à la ligne dans ses cases, puis glisse sur le côté.
- Site : `http(s)` seulement, dans le navigateur, son adresse au survol. Fichier :
  dans VS Code à la ligne (`--goto`), sinon l'Explorateur. **Un lien ne lance jamais
  un programme** (`opener`) et ne va jamais sur une autre machine (`found`).
- `written::bare` : le texte sans ses signes, pour la recherche et les cartes de côté.
- Ouverture agrandie : winit montrait la fenêtre petite, l'agrandissait, puis sa
  barre partait. `system::veil` la cache (DWM) jusqu'à ce qu'elle soit prête
  (`lift_veil`, 1,5 s au plus). `tools/window_check.py` dit chaque état et `veiled`.
- Photo : `TABLE=1` avec `tools/probe.py`.

## Logo à la porte bleue (2026-12-25)

Trois pistes montrées dans le chat ; le joueur a choisi la C : même forme, coins
plus doux, découpes qui ne se touchent plus, celle de droite en bleu (la porte
qu'on traverse au lancement).

- `ui/opening.rs` dessine le logo partout (page vide, barre du haut, lancement) :
  la porte (`DOOR`) y prend la couleur choisie dans les réglages, et s'allume
  quand le logo recule (`lit`).
- L'icône Windows (`assets/Ai-telier.ico`) reste bleue. Elle est dessinée par
  `python tools/icon.py [apercu.png]`, avec des mesures à part de 16 à 40 points
  pour tomber juste sur les points de l'écran. Changer le logo : les deux fichiers.

## Readme, guide et licence (2026-12-25)

- `README.md` présente l'app, `docs/GUIDE.md` dit comment elle marche. Les images
  (`docs/images`, WebP) viennent de `tools/probe.py` avec un projet au nom inventé et
  `FAKE_CLI_TITLES=1` pour de vrais titres. Jamais la page d'un projet : elle montre un
  chemin du PC.
- Licence voulue par le joueur (`LICENSE.md`) : tout est permis, y compris vendre ce qu'on
  crée avec l'app, sauf vendre l'app ou un clone. C'est la licence MIT avec la « Commons
  Clause » (textes officiels, ne pas les changer), plus une troisième partie écrite par nous :
  clones, contributions, et une licence changée vaut pour tout le monde. Pas relue par un juriste.

## Ce que vaut un forfait, en tokens (2026-12-25)

Demandé par le joueur : `.atelier\app\consommation.json`, une ligne par IA et par tranche
de 5 heures (pourcentages, tokens depuis le 0 %), et une estimation des tokens pour 100 %.

- `quota.rs`, appelé par `Atelier::read_usage` (toutes les 5 minutes, app ouverte). Le début
  d'une tranche est la fin dite par `/usage` moins 5 heures ; la semaine, moins 7 jours.
- Les tokens viennent des conversations gardées sur le PC (`~/.claude/projects`, sub agents
  compris, et `~/.gemini/antigravity-cli/brain`), pas des seules sessions de l'Ai-telier : le
  pourcentage les compte toutes. Une réponse compte une fois (`message.id`). Un fichier n'est
  relu qu'à partir de sa fin d'avant (`Ledger::read_to`).
- `total` = entrée + sortie, comme le compteur de l'Équipe ; le cache relu est à part.
- Pas compté : le site claude.ai, un autre PC, les comptes Claude ajoutés en plus.
- Codex : lui donner une `Reading` et de quoi lire ses réponses (`Answer`) suffit.
- Essai sur les vraies données, sans rien dépenser ni modifier :
  `cargo test --test real the_real_plans_in_tokens -- --ignored --nocapture`.
- Claude Code 2.1.358 écrit `· 2h 53m of 5h` avant `resets` : `parse_usage` lit les deux formes.
- Dans Git Bash, `claude -p /usage` devient un chemin Windows et part comme une vraie
  question : mettre `MSYS_NO_PATHCONV=1` devant.

## La prédiction de Claude Code dans le chat (2026-12-27)

Demandé par le joueur : en mode esthétique, voir la prédiction grise du terminal.

- Lue sur l'écran du terminal derrière (`Terminal::suggestion`, `find_suggestion`) : le texte pâle
  de sa ligne vide. Rien n'est demandé en plus à Claude. Écartés : `Try "…"` et ses astuces
  (`NOT_PREDICTED`), à compléter si une nouvelle version en montre d'autres.
- Affichée par `draft_field`, donc en grille, dans la barre de la roulette et sur la fiche de
  l'Équipe. Tab ou → l'écrit dans la ligne (`Chat::complete`), sans l'envoyer.
- Claude Code choisit quand il prédit : rien après la première réponse lors de l'essai. Claude
  seulement, pas Antigravity.
- En photo : `FAKE_CLI_SUGGESTS="mots"` avec `tools/probe.py`. En vrai :
  `cargo test --test real what_the_real_claude_predicts -- --ignored`.

## Page « Consommation » (branche `claude/usage-page`)

Maquette faite dans le chat et validée par le joueur. `src/ui/usage.rs`, `Tab::Usage`.

- S'ouvre par « Voir tout le détail », en bas du menu déplié, et par Ctrl+K. « Ce PC » (processeur, carte) y est.
- Les pourcentages viennent du dernier relevé (`state["usage"]`, `state["agy_usage"]`) ; les
  estimations et l'historique de `consommation.json`, relu hors de l'image quand il a changé.
- Barre hachurée : tranche sans tokens, donc faite ailleurs que sur ce PC.
- Style Performance : pas de dégradé dans les limites, pas de barres qui poussent, rien de redessiné au repos.
- Photo : `USAGE=1 ATELIER_PROBE_TAB=usage`, avec `ATELIER_PROBE_AI="Antigravity Gemini"` pour l'autre onglet.
- Le style « Actuel » s'appelle « Classique » à l'écran ; dans la config c'est toujours `usual`.

## Mêmes boutons au même endroit dans les trois styles (branche `claude/same-places`)

Demandé par le joueur : « juste avoir les boutons à la même place », et chaque style doit
pouvoir tout faire. Classique a pris la disposition de Verre et de Performance ; il garde
son allure (blocs encadrés, coins à 7 px, néon).

- **Un style change l'allure, jamais la place ni la présence d'un bouton.** Le test
  `every_button_keeps_its_place_in_every_finish` le vérifie, menu ouvert et replié : y ajouter
  tout nouveau bouton du menu.
- Classique : Connexions, Modèle local et Paramètres sont passés en bas (`dock`), la ligne
  Consommation est devenue les anneaux (remplacés depuis, voir « Forfaits en bas du menu »), Équipe/Roulette/Grille est au-dessus des sessions, les
  actions d'une session sont dans « ··· », le menu replié est la bulle.
- « Dans une barre » (icônes de la roulette) marche dans les trois styles, et une session
  seule a son icône partout.
- Reste propre au Verre : la discussion qui passe derrière les commandes (grisée ailleurs).
  Propre à Performance : le fond animé, grisé.
- Corrigé : en Performance, Équipe/Roulette/Grille était recouvert par le fond de la roulette,
  donc invisible. `roulette::ground` est maintenant peint avant (`App::panels`).

## Projets et discussions récents dans la barre (2026-12-27)

- `ui/recent.rs`, sous « En cours » : « Projets récents » puis « Discussions récentes »,
  4 lignes au plus chacun (`SHOWN`, limite voulue par le joueur pour l'instant).
- Un projet est classé par sa dernière discussion ; un clic ouvre sa page et le rend
  actif (2026-12-31). Au-delà de 4, « Tout voir › » mène à « Mes projets ».
- Les discussions sont celles en pause : les ouvertes et les sessions libres sont déjà listées
  dans « En cours », les terminées sont dans les archives.
- Tout suit le projet nommé en haut de la barre (demandé le 2026-12-31) : tâches et agents
  « En cours » (`App::of_project`), nombre en pause, discussions récentes. Les sessions
  libres restent toujours là : elles travaillent sur tous les projets.

## Une question ouvre la ligne d'écriture (2026-12-28)

Maquette `docs/maquettes/questions.html`, proposition B, choisie par le joueur avec le
jaune d'avant. La discussion ne bouge plus quand Claude pose une question.

- `ui/asked.rs` : la question, ses choix avec leur explication, « Réduire » et
  « Annuler ». Dans la barre de la roulette (`bar`), au-dessus de la ligne d'une session
  en grille (`question_over`), et dans la cartouche de l'Équipe. La place de la ligne
  « travaille… » est gardée tant que la question est là.
- `chat::menu` lit l'écran de Claude Code 2.1.358 : question sur plusieurs lignes, explications,
  noms des questions posées ensemble, cases à cocher, récapitulatif avant l'envoi.
- La réponse libre va dans le choix « Type something else » (`answer_freely`), où un
  chiffre n'est qu'une lettre : `choose` en sort d'abord le curseur. Si la question ne la
  prend pas en 3 s, le texte revient dans la ligne. Avec une image, ou pour une
  autorisation, le menu est fermé (Échap) puis le message part.
- Les chiffres du clavier choisissent seulement quand rien n'est en train d'être écrit.
- Contrôle avec le vrai Claude : `cargo test --test real a_question_of -- --ignored`
  (`ATELIER_REAL_CLAUDE`, `ATELIER_REAL_FOLDER`). Photo : `FAKE_CLI_ASKS=1` avec `probe.py`.

## Signes d'état dans le menu et la roulette (branche `claude/menu-signs`)

Maquette validée par le joueur (`docs/maquettes/icones-et-maquettes.html`).

- Le signe dit l'état ; qui dirige (`Mark` : rond de chef, losange de super agent) est en
  petit et gris après le nom. Depuis le 2027-01-02, les fiches de la vue Équipe ont aussi ce
  signe animé à la place de la marque : le rôle est écrit en bas de la fiche.
- `App::session_sign` : la même réponse partout. Une question dans les derniers mots compte ;
  elle est lue une fois par seconde dans `read_state` (`asks_in_words`), pas à chaque image.
- « En petit, on ne voit pas les points bouger » : les trois points d'une question sautent
  l'un après l'autre (`hop`), au lieu de seulement s'éclaircir.
- Corrigé : au repos, l'anneau de « travaille » ne tournait pas (`Shown::ring`).

## Maquettes dans l'app (branche `claude/mockups-in-app`)

Demandé par le joueur : qu'un agent montre une maquette « sans ouvrir un onglet google ».

- L'agent écrit un fichier .html et appelle `show_mockup` (`mcp.rs`, consigne dans
  `assets/mockup.md`, donnée à toutes les sessions). La discussion montre une carte ; un clic
  ouvre la page à droite (`ui/mockup.rs`). Aussi : « Voir la maquette » dans « ··· », et un clic
  sur le lien d'un .html. Une session déjà ouverte avant la mise à jour n'a pas l'outil.
- `page.rs` : la page est dessinée par WebView2 (moteur d'Edge, fourni avec Windows 11), avec
  le paquet `wry`. C'est une fenêtre posée sur la nôtre : **rien de nous ne peut être dessiné
  dessus**. Quand un menu, une bulle ou une fenêtre passe dessus, on la remplace par sa
  photo, puis elle revient (`place_mockup`).
- Ce que la page peut lire : les fichiers de page (html, css, js, images, sons) de son dossier,
  et les bibliothèques de cdnjs, jsdelivr, unpkg et Google Fonts. Pas d'autre site, pas de
  compte, pas de mémoire, pas de téléchargement. Un lien demande avant d'ouvrir le navigateur.
- Le fichier est réécrit : la page se recharge seule (regardé toutes les 0,7 s).
- À côté d'une maquette, la grille montre une discussion à la fois, comme la roulette.
- Voir : `ATELIER_PROBE_MOCKUP=page.html` avec `tools/probe.py` (la photo de la page) ou, pour la
  vraie page, `SHOTS=9 python tools/window_check.py out.png` (le reste de l'app n'y est pas).
- Pas vérifié sur l'écran du joueur : le clavier qui passe de la page à la discussion
  (`Page::leave`), et l'image pendant qu'on redimensionne.

## Forfaits en bas du menu (2026-12-28)

Demandé par le joueur, qui regrettait l'ancien détail du menu. Maquette :
`docs/maquettes/consommation-menu.html` (la troisième), changée ensuite à sa demande :
les 5 heures d'abord, la semaine une fois déplié.

- `plans_foot` dans `src/ui/usage.rs`, à la place des anneaux. Replié : une ligne par compte, sa
  limite de 5 heures (la plus haute des groupes d'Antigravity). Un clic déplie toutes les
  limites et l'heure où elles repartent, avec « Voir tout le détail » vers la page.
- Pas de ligne vide : un compte y entre quand il est connecté et en sort avec sa connexion
  (`state["plans"]`, puis `at_foot`). Quatre au plus (`ACCOUNTS`), dans l'ordre d'ajout ; les autres
  sont sur la page. Codex y entrera par `accounts()` le jour venu.
- Les comptes Claude ajoutés ont leurs limites lues par `/usage` dans leur dossier
  (`claude_info::usage_in`, `added_usage`), dès leur connexion puis toutes les 5 minutes. Sur la page :
  « Compte · nom », sans estimation ni historique, leurs tokens ne sont pas comptés.
- Photo avec des comptes : `ACCOUNTS=Perso,Travail` avec `tools/probe.py`.
- La hauteur du bas du menu est connue avant de dessiner (`plans_unfolded`) : rien ne tremble.
- Photo déplié : `ATELIER_PROBE_OPEN=consumption` avec `tools/probe.py`.

## Les quotas lus sans laisser de discussion (2026-12-28)

`claude -p` garde une conversation à chaque appel : la lecture des quotas en laissait une vide
toutes les cinq minutes dans `~/.claude/projects`. Elle passe maintenant
`--no-session-persistence`. **Ne pas le mettre à `ask_claude_with`** (titres, agent bloqué) :
ces conversations ont de vrais tokens, que `quota.rs` compte.

## La confiance d'un nouveau dossier, dans le chat (2026-12-31)

Claude Code 2.1.358 la demande sans numéros (« Trust this folder? », curseur sur « No, exit ») :
le mode esthétique ne la voyait pas.

- `chat::menu_by_cursor` lit les menus sans numéros qui finissent par « enter to confirm ».
  `choose` y déplace le curseur et n'appuie sur Entrée qu'une fois vu sur le bon choix.
- Échap y ferme la session : pas de « Annuler » (`Menu::trust`), et un message écrit pendant la
  question reste dans la ligne.
- Contrôle avec le vrai Claude, sans rien dépenser : `cargo test --test real the_trust -- --ignored`
  (`ATELIER_REAL_CLAUDE`). La question d'Antigravity garde « Répondre dans le terminal ».

## Blender dans l'équipe (2027-01-02)

- Quand Blender est ouvert dans l'Ai-telier, il a sa carte dans l'équipe montrée, sous
  le chef, avec la scène en petit (`paint_scene` dans `src/ui/team.rs`). Il est le même
  pour toutes les sessions : il suit l'équipe qu'on regarde, et n'est pas compté dans
  les agents. Sans aucune équipe, il reste dans la barre du bas.
- C'est l'image du panneau Blender, demandée à la taille de la carte (`ask_scene`), du
  côté où le joueur a tourné la scène. « En construction » et la lumière bleue : la
  scène a changé il y a moins de 4 s (`BUILDING`). Un clic ouvre le panneau.
- Blender ouvert dans sa propre fenêtre : la carte le dit, sans image.
- Sonde, avec le vrai Blender : `BLENDER=<blender.exe> ATELIER_PROBE_OPEN=blender-view
  ATELIER_PROBE_TEAM=1 python tools/probe.py sortie.png`.
