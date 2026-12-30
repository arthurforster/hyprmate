"""Checks that every translated README has the structure, code and links of the English one."""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FOLDER = ROOT / "docs" / "i18n"


def code(text):
    """Code blocks without comments. Diagrams and example requests to the agent are prose."""
    blocks = re.findall(r"^```(\w+)\n(.*?)^```", text, re.M | re.S)
    return [(lang, re.sub(r"[ \t]*--[ \t].*", "", body)) for lang, body in blocks if lang != "mermaid"]


def links(text, base):
    """Link targets, relative ones as a path inside the repository. The language bar differs."""
    found = [t for pair in re.findall(r"\]\(([^)]+)\)|<img src=\"([^\"]+)", text) for t in pair if t and t[0] != "#"]
    local = {(base / t).resolve() for t in found if "://" not in t and "README" not in t}
    return {t for t in found if "://" in t}, local


def structure(text):
    plain = re.sub(r"^```.*?^```", "", text, flags=re.M | re.S)
    headings = [len(h) for h in re.findall(r"^(#+) ", plain, re.M)]
    return {
        "headings": headings,
        "folded": text.count("<details>"),
        "notes": re.findall(r"^> \[!\w+\]", plain, re.M),
        "list items": len(re.findall(r"^- ", plain, re.M)),
        "table rows": len(re.findall(r"^\|", plain, re.M)),
    }


def anchors(text):
    """Links to headings of the same file that do not exist."""
    slugs = {re.sub(r"[^\w\- ]", "", h.lower()).replace(" ", "-") for h in re.findall(r"^#+ (.+)", text, re.M)}
    return set(re.findall(r"\]\(#([^)]+)\)", text)) - slugs


def main():
    english = (ROOT / "README.md").read_text()
    problems = []
    names = {ROOT / t for t in re.findall(r"\]\((docs/i18n/[^)]+)\)", english)}
    if names != set(FOLDER.glob("README.*.md")):
        problems.append("README.md: the language bar and docs/i18n do not match")
    for path in sorted(FOLDER.glob("README.*.md")):
        text = path.read_text()
        checks = structure(english) | {"code": code(english), "links": links(english, ROOT)}
        actual = structure(text) | {"code": code(text), "links": links(text, FOLDER)}
        problems += [f"{path.name}: {what} differ from README.md" for what in checks if checks[what] != actual[what]]
    for path in [ROOT / "README.md", *ROOT.glob("*.md"), *(ROOT / "docs").rglob("*.md")]:
        text = path.read_text()
        problems += [f"{path.relative_to(ROOT)}: broken link #{a}" for a in anchors(text)]
        for target in [t for pair in re.findall(r"\]\(([^)#]+)(?:#[^)]*)?\)|<img src=\"([^\"]+)", text) for t in pair if t]:
            file = (path.parent / target).resolve()
            if "://" not in target and file.is_relative_to(ROOT) and not file.exists():
                problems.append(f"{path.relative_to(ROOT)}: broken link {target}")
    print("\n".join(sorted(set(problems))) or "translations and links are fine")
    sys.exit(bool(problems))


if __name__ == "__main__":
    main()
