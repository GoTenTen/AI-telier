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


# What /usage prints, e.g. "Current week (all models): 24% used · resets Nov 4, 8pm (Europe/Paris)".
LIMIT = re.compile(r"^Current ([^:]+): (\d+)% used(?: · resets (.+?))?\s*$", re.M)
MONTHS = {"Jan": "janv.", "Feb": "févr.", "Mar": "mars", "Apr": "avr.", "May": "mai", "Jun": "juin",
          "Jul": "juil.", "Aug": "août", "Sep": "sept.", "Oct": "oct.", "Nov": "nov.", "Dec": "déc."}


def reset_time(text):
    """"Oct 31, 10:30pm (Europe/Paris)" -> "31 oct. 22:30"; as it is if unknown."""
    match = re.match(r"^([A-Z][a-z]{2}) (\d{1,2})(?:, (\d{1,2})(?::(\d{2}))?(am|pm))?", text or "")
    if not match or match.group(1) not in MONTHS:
        return text or ""
    month, day, hour, minute, half = match.groups()
    when = f"{int(day)} {MONTHS[month]}"
    if hour:
        hour = int(hour) % 12 + (12 if half == "pm" else 0)
        when += f" {hour}:{minute or '00'}"
    return when


def limit_name(name):
    """"session" -> "Session", "week (all models)" -> "Semaine", "week (Opus)" -> "Semaine · Opus"."""
    base, _, detail = name.partition(" (")
    label = {"session": "Session", "week": "Semaine"}.get(base.strip().lower(), base.strip().capitalize())
    detail = detail.rstrip(")")
    return label if not detail or detail == "all models" else f"{label} · {detail}"


def parse_usage(text):
    return [{"name": limit_name(name), "percent": int(percent), "resets": reset_time(resets or "")}
            for name, percent, resets in LIMIT.findall(text or "")]


def usage(claude, folder, env=None):
    """The plan's limits, as /usage shows them: [{"name", "percent", "resets"}],
    or None. A local command: it spends nothing. Run in a folder of its own,
    so its empty conversation is never mistaken for a panel's."""
    if not claude or not os.path.isfile(claude):
        return None
    os.makedirs(folder, exist_ok=True)
    try:
        done = subprocess.run([claude, "-p", "/usage", "--output-format", "json"], cwd=folder, env=env,
                              stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8",
                              errors="replace", timeout=90, creationflags=NO_WINDOW)
        result = json.loads(done.stdout).get("result", "")
    except (OSError, subprocess.TimeoutExpired, ValueError, AttributeError):
        return None
    return parse_usage(result) or None
