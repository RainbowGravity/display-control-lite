"""Check locales/*.json against locales/en.json.

Every language must have exactly the English keys, keep the {placeholders}
and avoid vendor brand names. Usage (from the MonitorControl folder):
    python -I tools/check_locales.py
"""
import codecs, glob, json, os, re, sys

# Vendor brand and feature names to keep out of the UI. Stored rot13-encoded so the
# names themselves don't end up in the repository.
BANNED = re.compile(codecs.decode(r'zfv|bcgvk|zlfgvp|tnzvat vagryyvtrapr|aniv ?xrl|avtug ?ivfvba|nv ?ivfvba|byrq pner|cerzvhz ?pbybh?e|fzneg ?pebffunve|fperra ?nffvfgnapr|fbhaq ?ghar|uqpe', 'rot13'), re.I)
PLACEHOLDER = re.compile(r'\{\w+\}')

en = json.load(open('locales/en.json', encoding='utf-8'))
bad = 0
for path in sorted(glob.glob('locales/*.json')):
    code = os.path.basename(path)[:-5]
    lang = json.load(open(path, encoding='utf-8'))
    problems = []
    if list(lang) != list(en):
        missing, extra = set(en) - set(lang), set(lang) - set(en)
        problems.append(f'missing {sorted(missing)}' if missing else '')
        problems.append(f'extra {sorted(extra)}' if extra else '')
        if not missing and not extra:
            problems.append('keys out of order')
    for k, v in lang.items():
        if not isinstance(v, str) or not v.strip():
            problems.append(f'{k}: empty')
            continue
        if sorted(PLACEHOLDER.findall(v)) != sorted(PLACEHOLDER.findall(en.get(k, ''))):
            problems.append(f'{k}: placeholders differ')
        if BANNED.search(v):
            problems.append(f'{k}: brand name in "{v}"')
    problems = [p for p in problems if p]
    bad += bool(problems)
    print(f'{code:6} {"ok" if not problems else "; ".join(problems)}')
sys.exit(1 if bad else 0)
