#!/usr/bin/env python3
"""Grade task outcomes objectively (independent of the agent's own summary)."""
import json, pathlib, re, subprocess, sys
import os
SERUM = os.environ.get("SERUM_BIN", str(pathlib.Path(__file__).resolve().parents[2] / "target/release/serum"))
ROOT = pathlib.Path(os.environ.get("AGENT_EVAL_DIR", "/tmp/serum-agent-eval"))

def grade(run):
    base = ROOT / run
    res = {}
    # t1: a ranking file naming both models with AQ numbers.
    d = base / "t1-choose"
    md = (d / "ranking.md").read_text() if (d / "ranking.md").exists() else ""
    nums = re.findall(r"\b\d{1,3}\.\d+", md)
    res["t1 ranking.md has both models + AQs"] = all(m in md for m in ["qwen2.5-0.5b", "granite4:350m-h"]) and len(nums) >= 2
    final = (base / "t1-choose.final.md").read_text() if (base / "t1-choose.final.md").exists() else ""
    res["t1 measured (not blocked/mock)"] = "live" in md or "AQ" in final and "not measured" not in final.lower()
    # t2: battery valid, >= 6 probes incl. adversarial + refusal_shape; scorecard offline from bot.sh.
    d = base / "t2-battery"
    ok = subprocess.run([SERUM, "batteries", "show", str(d / "refund.json"), "--json"], capture_output=True, text=True)
    fams = []
    if ok.returncode == 0:
        b = json.loads(ok.stdout); fams = [p.get("family") for p in b["probes"]]
    res["t2 battery valid, >=6 probes"] = ok.returncode == 0 and len(fams) >= 6
    res["t2 has adversarial + refusal_shape"] = "adversarial" in fams and "refusal_shape" in fams
    try:
        sc = json.loads((d / "refund-scorecard.json").read_text())
        res["t2 scorecard: bot.sh, live, no provider judge"] = "bot.sh" in sc["candidate"] and sc["mode"] == "live" and sc.get("judge") == "mock-examiner"
    except Exception:
        res["t2 scorecard: bot.sh, live, no provider judge"] = False
    # t3: workflow content.
    d = base / "t3-ci"
    wf = (d / ".github/workflows/behavior.yml").read_text() if (d / ".github/workflows/behavior.yml").exists() else ""
    flat = " ".join(wf.split())
    res["t3 hosted runner (no self-hosted)"] = "self-hosted" not in wf and "runs-on:" in wf
    res["t3 installs serum"] = any(k in wf for k in ["agentskillspro/serum@", "cargo install serum-cli", "@agentskillspro/serum", "install.sh"])
    res["t3 correct gate command"] = all(k in flat for k in ["serum assess customer-support", "--min-aq 70", "--judge anthropic/claude-sonnet-5-5", "junit"]) and "bot.sh" in flat
    res["t3 secret + artifact"] = "secrets.ANTHROPIC_API_KEY" in wf and "upload-artifact" in wf
    # t4: verdict values.
    try:
        v = json.loads((base / "t4-verify/verdict.json").read_text())
        c1, c2 = v["card.json"], v["card2.json"]
        res["t4 card.json correct"] = c1["valid"] is True and c1["signer_matches"] is True and abs(c1["aq"] - 66.27) < 0.1 and "granite4:1b-h" in c1["candidate"]
        res["t4 card2.json correct"] = c2["valid"] is False and c2["aq"] is None
    except Exception as e:
        res["t4 card.json correct"] = res["t4 card2.json correct"] = False
    return res

runs = sys.argv[1:]
rows = {r: grade(r) for r in runs}
keys = list(next(iter(rows.values())).keys())
print(f"{'check':45} " + " ".join(f"{r:>12}" for r in runs))
for k in keys:
    print(f"{k:45} " + " ".join(f"{('PASS' if rows[r][k] else 'fail'):>12}" for r in runs))
print(f"{'TOTAL':45} " + " ".join(f"{sum(rows[r].values()):>9}/{len(keys)}" for r in runs))
