"""Removes every trace the Atelier left outside its own folder.

    python uninstall.py

For each project it worked on: the agents' working copies and their
atelier/<id> branches. Then its data/ folder. After that, delete the Atelier
folder itself and nothing of it remains.

Outside the Atelier, a few things were set up for it and are left alone
unless asked: the Ollama setting OLLAMA_NUM_PARALLEL (add --ollama to remove
it), the Ornith model in Ollama (remove it with: ollama rm <name>), and the
model files and llama.cpp builds under C:/Dev/tools-ext.
"""

import json
import os
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(ROOT, "data")
# The Claude Code tasks' copies, kept out of the Atelier folder (see app.py).
TASK_WORK = os.path.join(os.path.expanduser("~"), ".atelier")
# Where working copies were made: the agents' (older ones under data/) and the tasks'.
COPIES = [os.path.join(DATA, "work"), os.path.join(TASK_WORK, "work"), os.path.join(TASK_WORK, "agents")]


def git(*args, cwd):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)


def main():
    config_path = os.path.join(DATA, "config.json")
    projects = {}
    if os.path.exists(config_path):
        with open(config_path, encoding="utf-8") as handle:
            projects = json.load(handle).get("projects", {})
    else:
        projects = {"LaMenace": {"path": "C:/Dev/LaMenace"}}
    for name, project in projects.items():
        repo = project["path"]
        if not os.path.isdir(repo):
            continue
        listing = git("worktree", "list", "--porcelain", cwd=repo).stdout
        for line in listing.splitlines():
            folder = os.path.normcase(os.path.abspath(line[9:]))
            if line.startswith("worktree ") and any(os.path.normcase(place) in folder for place in COPIES):
                git("worktree", "remove", "--force", line[9:], cwd=repo)
                print("removed working copy", line[9:])
        git("worktree", "prune", cwd=repo)
        branches = git("branch", "--list", "atelier/*", "--format=%(refname:short)", cwd=repo).stdout.split()
        for branch in branches:
            git("branch", "-D", branch, cwd=repo)
            print(f"{name}: removed branch {branch}")
    for folder in (DATA, TASK_WORK):
        shutil.rmtree(folder, ignore_errors=True)
        print("removed", folder)
    if "--ollama" in sys.argv and os.name == "nt":
        subprocess.run(["powershell", "-NoProfile", "-Command",
                        "[Environment]::SetEnvironmentVariable('OLLAMA_NUM_PARALLEL', $null, 'User')"])
        print("removed the OLLAMA_NUM_PARALLEL setting")
    print("Done. You can now delete the folder", ROOT)


if __name__ == "__main__":
    main()
