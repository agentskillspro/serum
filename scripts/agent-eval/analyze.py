#!/usr/bin/env python3
"""Summarize a Codex agent run: commands, failures, help lookups, final answer."""
import json, sys, pathlib, re
import os
run = pathlib.Path(os.environ.get("AGENT_EVAL_DIR", "/tmp/serum-agent-eval")) / sys.argv[1]
for t in ["t1-choose", "t2-battery", "t3-ci", "t4-verify"]:
    cmds, fails, helps, tools = [], 0, 0, []
    for line in (run / f"{t}.jsonl").read_text().splitlines():
        try:
            ev = json.loads(line)
        except Exception:
            continue
        it = ev.get("item", {})
        if ev.get("type") == "item.completed" and it.get("type") == "command_execution":
            c = it.get("command", "")
            code = it.get("exit_code")
            cmds.append((code, c, (it.get("aggregated_output") or "")[:160].replace("\n", " | ")))
            if code not in (0, None):
                fails += 1
            if "--help" in c or " help" in c:
                helps += 1
        if ev.get("type") == "item.completed" and it.get("type") == "mcp_tool_call":
            tools.append((it.get("tool"), it.get("status"), json.dumps(it.get("arguments"))[:120]))
    final = (run / f"{t}.final.md").read_text().strip() if (run / f"{t}.final.md").exists() else ""
    print(f"=== {t}: {len(cmds)} commands, {fails} failed, {helps} help lookups, {len(tools)} MCP calls")
    for code, c, out in cmds:
        c1 = re.sub(r"^/bin/bash -lc ", "", c)[:150]
        print(f"   [{code}] {c1}")
        if code not in (0, None):
            print(f"        -> {out}")
    for tl in tools:
        print(f"   [mcp] {tl}")
    print("   FINAL:", final.replace("\n", " ")[:400])
