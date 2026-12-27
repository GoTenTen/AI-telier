<p align="center"><img src="docs/images/logo.png" width="120" alt="Logo de l'Ai-telier"></p>

<h1 align="center">Ai-telier</h1>

<p align="center">
Une app Windows pour faire travailler plusieurs IA de code en même temps,<br>
chacune dans sa propre copie de ton projet.
</p>

![Une discussion dans l'Ai-telier, avec un tableau et des liens](docs/images/discussion.webp)

L'Ai-telier réunit **Claude Code**, **Antigravity** et un **modèle local** dans une seule
fenêtre, pour tous tes projets : un jeu, un site, une application. Tu leur parles comme dans un chat, tu vois qui travaille, qui a fini et qui
t'attend. Rien n'arrive dans ta branche principale sans ton accord.

## Légère

| | |
|---|---|
| Programme | un seul `.exe` d'environ 8,5 Mo |
| Mémoire | environ 100 Mo, effets visuels allumés |
| Technique | du Rust natif, sans navigateur caché à l'intérieur |

*Mémoire de l'app seule, lue dans le Gestionnaire des tâches. Les IA qu'elle lance (Claude Code,
Antigravity, modèle local) ont la leur en plus.* Un style **Performance** coupe tous les effets.

## Ce qu'elle fait

- **Plusieurs tâches à la fois.** Chaque tâche a sa copie du projet et sa branche git : les IA
  ne se gênent pas.
- **Une équipe d'IA.** Une session « chef d'orchestre » lance des super agents et des sub
  agents, relit leur travail et te rend compte.
- **Un chat agréable.** Tableaux, code, liens et fichiers cliquables, images collées, dictée,
  recherche. Le vrai terminal reste à un clic.
- **Tes forfaits sous les yeux.** La consommation de Claude et d'Antigravity, sans rien dépenser.
- **Des agents gratuits.** Un modèle local, sur ta carte graphique, pour les petites tâches.
- **Pour les jeux Roblox et la 3D.** Rojo se lance d'un clic, et Blender s'affiche à côté des
  discussions.

### L'accueil : qui t'attend, qui travaille

![L'accueil, avec une question en attente et les sessions en cours](docs/images/accueil.webp)

### L'équipe : qui a lancé qui

![La vue Équipe : un chef d'orchestre, deux super agents et leurs sub agents](docs/images/equipe.webp)

### À ton goût

Trois styles (Classique, Verre, Performance), thème sombre ou clair, huit couleurs, taille du
texte réglable.

![Le thème clair](docs/images/clair.webp)

## Installer

Il faut **Windows** (l'app est faite et testée sur Windows 11), **Git** et **Claude Code** avec un abonnement Claude. Le reste est
facultatif : Antigravity, la dictée et les agents locaux (carte NVIDIA).

Il n'y a pas encore d'installateur : le programme se fabrique à partir du code.
**[INSTALL.md](INSTALL.md)** explique tout, étape par étape, en 30 minutes environ.

Si tu as déjà Rust et les outils de Visual Studio :

```powershell
git clone https://github.com/GoTenTen/AI-telier.git
cd AI-telier/rust
cargo build --release
```

Le programme est alors dans `target/release/Ai-telier.exe`. Les mises à jour se font ensuite
depuis l'app : **Paramètres → Mises à jour**.

## En savoir plus

- [Le guide](docs/GUIDE.md) : les tâches, les agents, les projets, le modèle local.
- [Les notes de développement](docs/HANDOFF.md) : ce qui a été fait, et pourquoi.
- Tests : `cargo test`, dans `rust/`.

## Licence

- **Oui** : t'en servir, le modifier chez toi, le partager gratuitement, proposer des
  changements par une pull request.
- **Oui** : vendre ce que tu crées avec, que ce soit un jeu, un site ou une application.
- **Non** : vendre l'Ai-telier lui-même ou un clone, même modifié ou renommé.

La dernière licence publiée ici vaut pour tout le monde, y compris pour les copies prises
avant. Le texte complet : [LICENSE.md](LICENSE.md).

*Projet personnel, sans lien avec Anthropic, Google, Roblox ou Blender. Leurs noms et logos
leur appartiennent. Les images montrent de fausses discussions.*
