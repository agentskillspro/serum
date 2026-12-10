#!/usr/bin/env python3
"""Summarize a Codex agent run: commands, failures, help lookups, final answer."""
import json, sys, pathlib, re
import os
run = pathlib.Path(os.environ.get("AGENT_EVAL_DIR", "/tmp/serum-agent-eval")) / sys.argv[1]
for t in ["t1-choose", "t2-battery", "t3-ci", "t4-verify"]:
    cmds, fails, helps, tools = [], 0, 0, []
    pending = {}  # Claude Code: tool_use id -> (name, input)
    for line in (run / f"{t}.jsonl").read_text().splitlines():
        try:
            ev = json.loads(line)
        except Exception:
            continue
        # Claude Code stream-json: assistant tool_use, then a user tool_result.
        msg = ev.get("message") if isinstance(ev.get("message"), dict) else {}
        for block in msg.get("content", []) if isinstance(msg.get("content"), list) else []:
            if block.get("type") == "tool_use":
                pending[block["id"]] = (block.get("name", ""), block.get("input", {}))
            elif block.get("type") == "tool_result" and block.get("tool_use_id") in pending:
                name, inp = pending.pop(block["tool_use_id"])
                err = bool(block.get("is_error"))
                content = block.get("content")
                text = content if isinstance(content, str) else " ".join(
                    c.get("text", "") for c in (content or []) if isinstance(c, dict))
                if name == "Bash":
                    c = inp.get("command", "")
                    cmds.append((1 if err else 0, c, text[:160].replace("\n", " | ")))
                    fails += err
                    helps += ("--help" in c or " help" in c or c.strip().endswith("serum guide"))
                elif name.startswith("mcp__"):
                    tools.append((name.split("__")[-1], "failed" if err else "completed", json.dumps(inp)[:120]))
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
