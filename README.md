# Atelier

Plusieurs agents locaux (modèle Ornith, sur ta carte graphique) qui
travaillent en même temps sur un projet, chacun dans sa copie et sa branche,
avec Claude Code comme chef d'orchestre.

## Lancer

**Double-clic sur `Atelier.pyw`.** La page s'ouvre dans le navigateur
(http://127.0.0.1:7878), sans fenêtre noire. Si l'Atelier tourne déjà, le
double-clic rouvre juste la page. Bouton **Nouvel agent** : une tâche, et
l'agent part ; chaque colonne montre ce qu'il fait, sa vitesse et ses
changements. Bouton **Arrêter l'Atelier** pour tout couper. Journal :
`data/atelier.log`.

**Barre des tâches** : clic droit sur `Atelier.lnk` (dans ce dossier), puis
« Épingler à la barre des tâches ».

- Avec **llama.cpp** dans `C:\Dev\tools-ext\llama\` : les agents tournent
  vraiment en même temps (4 par défaut).
- Sans : Ollama les fait passer un par un.

## Avec Claude Code

Bouton **Claude Code** dans l'Atelier : il s'ouvre dans ce dossier, avec ses
consignes (`CLAUDE.md`) et ses outils déjà autorisés (`.mcp.json`,
`.claude/settings.json`) : lancer un agent, lire son journal, voir ses
changements, l'arrêter, le supprimer. La première fois, il demande de se
connecter à ton compte Claude.

## Ce que fait un agent

Il ne peut lire et écrire que dans sa copie de travail, et ne lance qu'une
commande : les tests du projet. Quand il a fini, ses changements sont
enregistrés sur sa branche `atelier/<id>`. Rien ne touche `main`.

## Désinstaller

```bash
python uninstall.py        # copies de travail, branches atelier/*, données
python uninstall.py --ollama   # en plus : le réglage OLLAMA_NUM_PARALLEL
```

Puis désépingler l'Atelier de la barre des tâches (clic droit, « Détacher »)
et supprimer le dossier `C:\Dev\Atelier`. Le modèle Ornith reste dans
Ollama : `ollama rm hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q5_K_M` pour l'enlever.
Rien d'autre n'a été installé : pas de paquet, pas de registre, pas de
raccourci.
