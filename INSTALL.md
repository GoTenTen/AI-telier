# Installer l'Ai-telier à la main

Ce guide installe l'Ai-telier (la version Rust, `Ai-telier.exe`) sur un PC
Windows, **sans Claude Code pour t'aider**. Fais les étapes dans l'ordre.
Les commandes se tapent dans **PowerShell** (touche Windows, tape
`PowerShell`, Entrée). Copie-colle chaque commande en entier.

En gros :

| Étape | Quoi | Obligatoire ? |
|---|---|---|
| 1 | Git pour Windows | oui |
| 2 | Les outils pour fabriquer le programme (Visual Studio Build Tools et Rust) | oui |
| 3 | Télécharger le code | oui |
| 4 | Fabriquer `Ai-telier.exe` | oui |
| 5 | Le raccourci dans le menu Démarrer et la barre des tâches | conseillé |
| 6 | Claude Code | oui |
| 7 | Antigravity (les super agents Gemini) | non |
| 8 | La dictée (Whisper) | non, carte NVIDIA nécessaire |
| 9 | Les agents locaux (OpenCode et le modèle Bonsai) | non, grosse carte NVIDIA nécessaire |
| 10 | Rojo, pour les projets Roblox | seulement pour un jeu Roblox |

Compte environ 30 minutes pour les étapes 1 à 6, surtout de l'attente de
téléchargement.

---

## 1. Git pour Windows

L'Ai-telier s'en sert pour les copies de projet, les branches, et ses
terminaux (Git Bash).

1. Va sur https://gitforwindows.org et clique sur **Download**.
2. Lance l'installateur et garde tous les choix proposés (Suivant, Suivant…).
3. Vérifie : ferme puis rouvre PowerShell, et tape :

   ```powershell
   git --version
   ```

   Une ligne comme `git version 2.x` doit s'afficher.

4. Donne ton nom et ton e-mail à Git (ils signent tes commits) :

   ```powershell
   git config --global user.name "Ton nom"
   git config --global user.email "ton@email"
   ```

## 2. Les outils pour fabriquer le programme

Le code est en Rust : il faut le **compiler**, c'est-à-dire le transformer en
`Ai-telier.exe`. Il faut deux choses.

### 2a. Visual Studio Build Tools (le « lieur » de Microsoft)

1. Va sur https://visualstudio.microsoft.com/fr/visual-cpp-build-tools/ et
   télécharge **Build Tools pour Visual Studio**.
2. Lance-le. Dans la liste, coche **Développement Desktop en C++**. Laisse
   les cases cochées à droite telles quelles : elles comprennent le
   « SDK Windows », indispensable pour mettre le logo dans le programme.
3. Clique sur **Installer** (plusieurs Go, ça prend un moment).

### 2b. Rust

1. Va sur https://rustup.rs, télécharge **rustup-init.exe** et lance-le.
2. Une fenêtre noire pose une question : tape `1` puis Entrée (installation
   par défaut).
3. Ferme puis rouvre PowerShell, et vérifie :

   ```powershell
   cargo --version
   ```

   Une ligne comme `cargo 1.9x` doit s'afficher. Il faut **Rust 1.92 ou
   plus récent** ; sinon, mets-le à jour :

   ```powershell
   rustup update
   ```

## 3. Télécharger le code

Choisis un dossier, par exemple `C:\Dev`, et récupère le dépôt :

```powershell
mkdir C:\Dev -Force
cd C:\Dev
git clone https://github.com/GoTenTen/AI-telier.git Atelier-rust
cd Atelier-rust
git checkout main
```

## 4. Fabriquer `Ai-telier.exe`

```powershell
cd C:\Dev\Atelier-rust\rust
cargo build --release
```

La première fois, ça prend 3 à 10 minutes. Ça se termine par une ligne
`Finished release`. Le programme est alors ici :

```
C:\Dev\Atelier-rust\rust\target\release\Ai-telier.exe
```

C'est un seul fichier, qui contient tout (logo et consignes compris).
Double-clique dessus pour vérifier que la fenêtre s'ouvre, puis referme-la.

## 5. Le raccourci (menu Démarrer et barre des tâches)

Cette commande crée « Ai-telier » dans le menu Démarrer, avec son logo :

```powershell
$exe = "C:\Dev\Atelier-rust\rust\target\release\Ai-telier.exe"
$lnk = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Ai-telier.lnk"
$s = (New-Object -ComObject WScript.Shell).CreateShortcut($lnk)
$s.TargetPath = $exe
$s.WorkingDirectory = Split-Path $exe
$s.IconLocation = "$exe,0"
$s.Save()
```

Pour la barre des tâches : ouvre le menu Démarrer, tape `Ai-telier`, clic
droit sur le résultat, **Épingler à la barre des tâches**.

## 6. Claude Code

C'est l'IA principale de l'Ai-telier (les tâches, le chef d'orchestre). Il
faut un abonnement Claude (Pro ou Max).

1. Installe-le :

   ```powershell
   irm https://claude.ai/install.ps1 | iex
   ```

   Il s'installe dans `C:\Users\<toi>\.local\bin\claude.exe` : c'est là que
   l'Ai-telier le cherche.

2. Connecte-toi : tape `claude` dans PowerShell, suis la page de connexion
   qui s'ouvre dans le navigateur, puis quitte avec `/exit`. Tu peux aussi
   te connecter depuis l'Ai-telier : **Paramètres**, carte **Claude Code**,
   **Se connecter**.

## 7. Antigravity (facultatif)

Pour les **super agents** (« Nouveau super agent »), qui tournent sur les
modèles de Google.

1. Installe-le :

   ```powershell
   irm https://antigravity.google/cli/install.ps1 | iex
   ```

   Il s'installe dans `C:\Users\<toi>\AppData\Local\Programs\agy\bin\agy.exe`,
   où l'Ai-telier le trouve tout seul.

2. Connecte-toi depuis l'Ai-telier : **Paramètres**, carte **Antigravity**,
   **Se connecter**.

L'Ai-telier met Antigravity à jour tout seul à chaque ouverture, sans
fenêtre. Le bouton **Mettre à jour Antigravity** de la même carte le fait à
la demande.

## 8. La dictée, avec Whisper (facultatif)

Le bouton micro à côté de la barre de saisie. Il faut une **carte graphique
NVIDIA** avec au moins 1,5 Go de mémoire libre. Sans elle, le micro reste
barré.

1. Va sur https://github.com/ggml-org/whisper.cpp/releases, ouvre la
   dernière version, et télécharge **`whisper-bin-win-cuda-12.4.0-x64.zip`**
   (dans « Assets »).
2. Crée le dossier `C:\Users\<toi>\AppData\Local\Programs\whisper` et
   décompresse le zip dedans. Il faut que `whisper-cli.exe` soit
   **directement** dans ce dossier, pas dans un sous-dossier.
3. Télécharge le modèle de voix (environ 550 Mo) **dans le même dossier** :

   https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin

Pour finir, le dossier doit contenir `whisper-cli.exe` et
`ggml-large-v3-turbo-q5_0.bin`.

## 9. Les agents locaux (facultatif)

Des agents gratuits qui tournent sur ta carte graphique. Le modèle prévu
(Bonsai 2 27B) prend **environ 10 Go de mémoire de carte** : sur la plupart
des PC portables, ça ne passera pas. Tu peux sauter cette étape ; le reste
de l'Ai-telier marche sans.

1. **OpenCode** : sur https://github.com/anomalyco/opencode/releases,
   télécharge **`opencode-windows-x64.zip`**. Décompresse `opencode.exe` dans
   un dossier `vendor\opencode` **à côté de `Ai-telier.exe`** :

   ```
   C:\Dev\Atelier-rust\rust\target\release\vendor\opencode\opencode.exe
   ```

2. **llama.cpp, version de PrismML** : sur
   https://github.com/PrismML-Eng/llama.cpp/releases, télécharge le zip qui
   finit par **`bin-win-cuda-12.4-x64.zip`**. S'il y a aussi un zip
   `cudart-…-cuda-12.4-x64.zip`, prends-le aussi. Décompresse les deux dans
   `C:\Dev\tools-ext\llama-prism`, où doit se trouver `llama-server.exe`.
3. **Le modèle** : télécharge **`Ternary-Bonsai-2-27B-PTQ1_0.gguf`** depuis
   https://huggingface.co/prism-ml/Ternary-Bonsai-2-27B-gguf (onglet
   « Files ») dans `C:\Dev\tools-ext\models`.
4. Dans l'Ai-telier, page **Modèle local**, lance le modèle.

Si tu mets ces fichiers ailleurs, indique les chemins dans le fichier de
réglages (voir « Les réglages » plus bas), aux lignes `llama.server`,
`llama.model` et `opencode`.

## 10. Rojo, pour les projets Roblox (facultatif)

Seulement pour un jeu Roblox. Installe **Rokit**
(https://github.com/rojo-rbx/rokit, section « Installation »), puis dans le
dossier du jeu :

```powershell
rokit install
```

L'Ai-telier trouve Rojo dans `C:\Users\<toi>\.rokit\bin`.

---

## Premier lancement

1. Ouvre l'Ai-telier (menu Démarrer ou barre des tâches).
2. Page **Mes projets**, **Ajouter un dossier** : choisis le dossier de ton
   projet. Il doit être un dépôt Git, par exemple un `git clone` de ton jeu.
3. **Paramètres → Comptes** : vérifie que Claude Code (et Antigravity si tu
   l'as) affiche **Connecté**.
4. Page **Travail** : **Session libre** pour parler au chef d'orchestre,
   **Nouvelle tâche** pour lancer Claude sur une tâche.

## Les réglages

L'Ai-telier range tout dans `C:\Users\<toi>\.atelier` :

- `app\config.json` : les réglages (chemins des programmes, projets,
  comptes). Il est créé au premier lancement ; ferme l'Ai-telier avant de le
  modifier avec le Bloc-notes.
- `work\`, `agents\` : les copies de projet des tâches et des agents.

L'Ai-telier écoute sur le port 7879 de ton PC (seulement en local).

## Mettre à jour l'Ai-telier

Le plus simple : **Paramètres → Mises à jour → Mettre à jour**, puis **Redémarrer**.

**Si la nouvelle version ne va pas** : au même endroit, **Revenir à la version d'avant**. L'app
garde toujours celle d'avant. Si l'Ai-telier ne s'ouvre même plus, double-clique
`Revenir a la version d'avant.cmd`, dans `C:\Dev\Atelier-rust`. Recommencer remet l'autre.

À la main : **ferme l'Ai-telier d'abord**, sinon Windows refuse de remplacer le fichier
(« Accès refusé »). Puis :

```powershell
cd C:\Dev\Atelier-rust
git pull
cd rust
cargo build --release
```

Le raccourci pointe toujours vers le bon fichier : rien d'autre à faire.

## En cas de problème

| Ce que tu vois | Ce qu'il faut faire |
|---|---|
| `link.exe not found` ou `rc.exe` introuvable pendant `cargo build` | Étape 2a : il manque **Développement Desktop en C++** dans les Build Tools. |
| `Accès refusé (os error 5)` pendant `cargo build` | L'Ai-telier est ouvert : ferme-le (bouton **Arrêter**) et relance. |
| `cargo` ou `git` « n'est pas reconnu » | Ferme et rouvre PowerShell après l'installation. Sinon, redémarre le PC. |
| L'Ai-telier ne s'ouvre plus après une mise à jour | Double-clique `Revenir a la version d'avant.cmd` dans `C:\Dev\Atelier-rust`. |
| Le micro reste barré | Il faut une carte NVIDIA avec 1,5 Go libres, et l'étape 8. Passe la souris sur le micro : il dit pourquoi. |
| « Antigravity n'est pas installé » | Étape 7, puis rouvre l'Ai-telier. |
| Une IA ne démarre pas | Vérifie son chemin dans `C:\Users\<toi>\.atelier\app\config.json`. |

## Désinstaller

1. Ferme l'Ai-telier.
2. Supprime le raccourci du menu Démarrer :
   `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Ai-telier.lnk`.
3. Supprime `C:\Dev\Atelier-rust` (le code et le programme) et
   `C:\Users\<toi>\.atelier` (les réglages et les copies de projet ; ton
   projet d'origine n'est pas touché).
