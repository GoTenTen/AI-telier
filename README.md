# Atelier

Plusieurs agents locaux (modèle Ornith, sur ta carte graphique) qui
travaillent en même temps sur un projet, chacun dans sa copie et sa branche,
avec Claude Code comme chef d'orchestre.

## Lancer

**Clic sur l'icône épinglée, ou double-clic sur `Atelier.pyw`.** L'Atelier
s'ouvre dans sa propre fenêtre (http://127.0.0.1:7878). S'il tourne déjà,
le clic rouvre juste la fenêtre. Bouton **Nouvel agent** : une tâche, et
l'agent part ; chaque colonne montre ce qu'il fait, sa vitesse et ses
changements. Fermer la fenêtre arrête l'Atelier (au bout de 2 min 30), le
bouton **Arrêter l'Atelier** tout de suite. Journal : `data/atelier.log`.

**Barre des tâches** : clic droit sur `Atelier.lnk` (dans ce dossier), puis
« Épingler à la barre des tâches ».

- Avec **llama.cpp** dans `C:\Dev\tools-ext\llama\` : les agents tournent
  vraiment en même temps (4 par défaut).
- Sans : Ollama les fait passer un par un.

## Terminaux dans la fenêtre

**+ Claude Code** ouvre Claude Code dans un panneau de l'Atelier, **+ Terminal**
un Git Bash, à côté des colonnes des agents. Plusieurs à la fois si tu veux ;
« Fermer » sur un panneau l'arrête. Ils s'arrêtent tous avec l'Atelier.
(pywinpty et xterm.js, rangés dans `vendor/` et `atelier/static/`.)

## Avec Claude Code

Bouton **+ Claude Code** dans l'Atelier : il s'ouvre dans ce dossier, avec ses
consignes (`CLAUDE.md`) et ses outils (`.mcp.json`) : lancer un agent, lire
son journal, voir ses changements, l'arrêter, le supprimer. La première fois,
il demande de se connecter à ton compte Claude, puis de faire confiance au
dossier et à l'outil `atelier` : réponds oui.

## Ce que fait un agent

Il ne peut lire et écrire que dans sa copie de travail, et ne lance qu'une
commande : les tests du projet. Quand il a fini, ses changements sont
enregistrés sur sa branche `atelier/<id>`. Rien ne touche `main`.

## Désinstaller

```bash
python uninstall.py           # copies de travail, branches atelier/*, données
python uninstall.py --ollama  # en plus : le réglage OLLAMA_NUM_PARALLEL
```

Puis détacher l'Atelier de la barre des tâches (clic droit, « Détacher ») et
supprimer le dossier `C:\Dev\Atelier`. Le modèle Ornith reste dans Ollama :
`ollama rm hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M` pour l'enlever. Rien
d'autre n'a été installé pour l'Atelier : pas de paquet, pas de registre.

Claude Code a son propre installeur (dans `.local\bin` de ton profil) : le
garder ou non ne change rien à l'Atelier. Ne supprime pas le dossier
`.claude` de ton profil : l'app Claude s'en sert aussi.
