"""What Claude Code says about itself: the account it is signed in with, and
the exact model each session really runs (its conversation records it).
"""

import glob
import json
import os
import re
import subprocess

NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)
PROJECTS = os.path.join(os.path.expanduser("~"), ".claude", "projects")
PLANS = {"pro": "Pro", "max": "Max", "team": "Team", "enterprise": "Enterprise", "free": "Free"}
MODEL_ID = re.compile(r'"model":"(claude-[a-z0-9-]+)"')
TAIL = 256 * 1024  # the end of a conversation is enough to find its last model


def model_label(ident):
    """claude-opus-5-5 -> Opus 5.5, claude-fable-5-1-20261001 -> Fable 5.1."""
    match = re.match(r"^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$", ident or "")
    if not match:
        return ident or ""
    family, major, minor = match.groups()
    return f"{family.capitalize()} {major}" + (f".{minor}" if minor else "")


def account(claude):
    """{"plan": "Pro", "email": ...} for the signed-in account, or None."""
    if not claude or not os.path.isfile(claude):
        return None
    try:
        done = subprocess.run([claude, "auth", "status", "--json"], capture_output=True, text=True,
                              encoding="utf-8", errors="replace", timeout=30, creationflags=NO_WINDOW)
        status = json.loads(done.stdout)
    except (OSError, subprocess.TimeoutExpired, ValueError):
        return None
    if not isinstance(status, dict) or not status.get("loggedIn"):
        return None
    kind = str(status.get("subscriptionType") or "")
    return {"plan": PLANS.get(kind.lower(), kind.capitalize()), "email": str(status.get("email") or "")}


def conversations(folder, projects=None):
    """Where Claude Code keeps the conversations started in a folder."""
    return os.path.join(projects or PROJECTS, re.sub(r"[^A-Za-z0-9]", "-", os.path.abspath(folder)))


def session_model(folder, since, resumed=False, projects=None):
    """The model of a session's conversation, or "" before its first answer.
    Its conversation is the newest one created in its folder since it
    started; other sessions may share the folder (the Atelier's own). A
    resumed task continues an older one: then the newest one written to."""
    pattern = os.path.join(conversations(folder, projects), "*.jsonl")
    files = [f for f in glob.glob(pattern) if os.path.getctime(f) >= since - 2]
    if not files and resumed:
        files = [f for f in glob.glob(pattern) if os.path.getmtime(f) >= since - 2]
    if not files:
        return ""
    newest = max(files, key=os.path.getmtime)
    try:
        with open(newest, "rb") as handle:
            handle.seek(max(0, os.path.getsize(newest) - TAIL))
            found = MODEL_ID.findall(handle.read().decode("utf-8", errors="replace"))
    except OSError:
        return ""
    return found[-1] if found else ""
