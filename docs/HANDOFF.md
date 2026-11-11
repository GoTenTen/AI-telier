# Handoff — où en est l'Ai-telier

À lire en reprenant le travail sur un autre PC (ou dans une nouvelle session
Claude Code). Mis à jour le 2026-11-10.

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
  `ATELIER_PROBE_SHELLS` et `ATELIER_PROBE_OPEN` (`shell`, `changes`)
  choisissent ce qui est ouvert.

## Façon de travailler

- Une branche par fonctionnalité ; rien dans `main` sans l'accord du joueur ;
  rien n'est poussé sans son accord.
- Commits en anglais, à l'impératif, terminés par la ligne `Co-Authored-By`.
- L'interface et les messages au joueur sont en français, simples.
- `cargo test` doit passer (210 tests au 2026-11-10, plus 4 « vrais » essais
  ignorés par défaut : `cargo test --test real -- --ignored --nocapture`).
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

## À vérifier en vrai (les tests ne le couvrent pas)

- Une mission avec **IA : Claude Code** : une commande non autorisée doit
  partir vers le chef (le hook n'a été testé que contre la documentation de
  Claude Code).
- La dictée avec un vrai micro, et une vraie session Claude.
- **Fusionner** sur un vrai projet (fins de ligne CRLF, gros diff).
- L'onglet **Connexions** et la carte « Connexion de … à Studio » avec un vrai
  Rojo et un vrai Studio (les tests utilisent des faux). GitHub est vérifié par
  `git ls-remote`, sans jamais ouvrir de fenêtre de mot de passe.
- **Blender** (onglet Connexions, « Ouvrir Blender ») avec le vrai Blender ouvert :
  le module doit se relier seul, et `blender_scene`, `blender_run`, `blender_look`
  doivent répondre depuis une session Claude. L'installation du module sans fenêtre
  est couverte par `cargo test --test real the_real_blender -- --ignored`.
- **Panneau Blender** (branche `claude/blender-view`) : le sens de rotation au
  glisser et le zoom, la netteté de l'image, et une vraie session qui construit un
  objet sous les yeux du joueur. Le Blender sans fenêtre est couvert par
  `cargo test --test real the_real_blender_shows -- --ignored`.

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
5. Retirer l'ancienne version Python (`Atelier.pyw`, `atelier/`,
   `mcp_server.py`) une fois la version Rust seule utilisée : moins de code
   à entretenir.
