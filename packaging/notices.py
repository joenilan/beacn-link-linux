"""Add the declared SPDX texts for crates that ship no license file."""
import json, re, sys

out, manifest, notices = sys.argv[1:]

data = json.load(open(manifest))
text = open(notices).read()
missing = []
for w in data["warnings"]:
    m = re.match(r"No readable license/notice text for (\S+) (\S+)$", w)
    if m:
        missing.append(m.groups())
licenses = {p["name"] + " " + p["version"]: p.get("license") or "" for p in data["packages"]}
if missing:
    text += ("\n\n" + "=" * 78 + "\nPackages whose source archive contains no license file\n" + "=" * 78 +
             "\nFor the packages below, the published crate archive ships no license or notice\n"
             "file. Each is listed with the license expression declared in its Cargo\n"
             "metadata, followed by the standard text of that license from SPDX\n"
             "license-list-data v3.27.0. No copyright holder line was available upstream.\n")
    used = set()
    for name, version in missing:
        expr = licenses.get(f"{name} {version}", "")
        ids = sorted(set(re.findall(r"[A-Za-z0-9.\-]+", expr)) - {"OR", "AND", "WITH"})
        text += f"\n- {name} {version}: {expr}\n"
        used.update(ids)
    for spdx in sorted(used):
        try:
            body = open(f"packaging/licenses/{spdx}.txt").read()
        except FileNotFoundError:
            sys.exit(f"release: no standard text for {spdx} in packaging/licenses")
        text += "\n" + "-" * 78 + f"\n{spdx}\n" + "-" * 78 + "\n" + body
open(out, "w").write(text)
print(f"Notices: {len(data['packages'])} packages, {len(missing)} with declared-license texts")
