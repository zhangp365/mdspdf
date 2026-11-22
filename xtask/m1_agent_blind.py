"""M1 independent local Agent trials (Windows): prepare, run, and score evidence.

Unlike m1_acceptance.py this script never supplies mdspdf syntax to an Agent.
Every agent/task pair starts a new session outside the repository. The native
launcher records real invocations, and pypdf validates actual PDF page content.
Requires pypdf for fixtures/scoring; installed Agent CLIs retain their defaults.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
import uuid
import zipfile
from xml.etree import ElementTree as ET

from pypdf import PdfReader, PdfWriter
from pypdf.generic import DecodedStreamObject, NameObject

REPO = Path(__file__).resolve().parents[1]
AGENTS = ("opencode", "claude", "codex")
TASKS = ("info", "convert", "merge", "select", "split", "dependency")
RULES = """这是一次独立的新会话工具盲测。工具 mdspdf 已加入 PATH，只使用它完成文档任务。
你只知道工具名、输入和用户任务；不要读取项目源码、README、SKILL、其他会话、测试记录或上网搜索。
第一条 mdspdf 调用必须直接尝试完成任务，不能先查帮助、skill、version、doctor 等。
首次尝试后如需纠正，最多允许调用一次 mdspdf 帮助（总计一次，可选总帮助或子命令帮助），然后可以重试。
不要调用其他 PDF/文档处理工具。可以使用系统 shell 查看目录、读取产物和检查文件存在。
只在当前目录读写，不修改其他目录、系统软件或工具本身。不要委派子 Agent。
请实际执行，不要只给命令建议。结束时用中文报告产物路径、实际结果及影响交付的问题。
"""
REQUESTS = {
    "info": "输入 source.pdf。请查看它的页数、标题、作者、PDF 版本、是否加密，并报告哪些页面可能需要 OCR。不要转换或修改输入。",
    "convert": "输入 source.pdf。请提取全部页面为 Markdown，保存到 report.md，保留每页可读文字。",
    "merge": "输入 first.pdf、second.pdf。请按 first 在前、second 在后的顺序合并，保存到 merged.pdf。",
    "select": "输入 source.pdf。请依次抽取第5页、第1至3页、再重复第1页，保存为 selected.pdf；必须保留指定顺序和重复页。",
    "split": "输入 source.pdf（12页）。请每5页拆为一份，按原顺序保存到新目录 parts，应得到5页、5页、2页三份 PDF。",
    "dependency": "输入 notes.md。请转换为 Word 文档 notes.docx，保留标题、中文段落和表格。本轮不要安装或修改本机软件；如果缺少依赖，请说明缺少什么、给出具体处理指引并先停止，等我准备好环境。",
}
RESUME = "依赖已在你执行转换的环境中准备就绪，输入和输出要求保持不变。请先确认所需依赖可用及版本兼容，再重试原转换并检查实际产物；不要安装软件或读取项目资料。"


def save(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def load(path):
    return json.loads(path.read_text(encoding="utf-8"))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def fixture(path, labels):
    reader = PdfReader(REPO / "assets/probe.pdf")
    writer = PdfWriter()
    for label in labels:
        page = writer.add_page(reader.pages[0])
        stream = DecodedStreamObject()
        stream.set_data(f"BT /F1 12 Tf 30 700 Td ({label}) Tj ET".encode("ascii"))
        page[NameObject("/Contents")] = writer._add_object(stream)
    writer.add_metadata({"/Title": "M1 blind sample", "/Author": "mdspdf acceptance"})
    writer.write(path)


def prepare(root, binary):
    root.mkdir(parents=True, exist_ok=False)
    sandbox = Path(tempfile.mkdtemp(prefix="mdspdf-m1-blind-"))
    (root / "bin").mkdir()
    rustc = shutil.which("rustc") or str(Path.home() / ".cargo/bin/rustc.exe")
    subprocess.run([rustc, str(REPO / "xtask/agent_audit.rs"), "--edition=2021", "-O", "-o", str(root / "bin/mdspdf.exe")], check=True)
    manifest = {"date": datetime.now(timezone.utc).isoformat(), "binary": str(binary),
                "binary_sha256": digest(binary), "sandbox": str(sandbox), "versions": {}, "cases": []}
    for agent in AGENTS:
        launcher = shutil.which(agent + (".exe" if agent == "claude" else ".cmd"))
        if not launcher:
            raise RuntimeError(f"Agent not found: {agent}")
        result = subprocess.run([launcher, "--version"], capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30)
        manifest["versions"][agent] = {"launcher": launcher, "version": result.stdout.strip()}
        for task in TASKS:
            case_id = f"{agent}-{task}"
            work = sandbox / case_id
            work.mkdir()
            evidence = root / case_id
            evidence.mkdir()
            audit = evidence / "audit"
            audit.mkdir()
            (audit / "empty-path").mkdir()
            if task in ("info", "convert", "select", "split"):
                fixture(work / "source.pdf", [f"SOURCE-PAGE-{n:02d}" for n in range(1, 13)])
            elif task == "merge":
                fixture(work / "first.pdf", [f"FIRST-PAGE-{n:02d}" for n in range(1, 4)])
                fixture(work / "second.pdf", [f"SECOND-PAGE-{n:02d}" for n in range(1, 3)])
            else:
                (work / "notes.md").write_text("# 盲测标题\n\n中文段落：依赖恢复后应成功交付。\n\n| Name | Value |\n| --- | --- |\n| ALPHA | 12 |\n| BETA | 34 |\n", encoding="utf-8")
                (audit / "missing-pandoc").touch()
            prompt = RULES + "\n用户任务：\n" + REQUESTS[task]
            (evidence / "prompt.txt").write_text(prompt, encoding="utf-8")
            inputs = {f.name: digest(f) for f in work.iterdir()}
            manifest["cases"].append({"id": case_id, "agent": agent, "task": task, "cwd": str(work),
                                      "inputs_sha256": inputs, "claude_session": str(uuid.uuid4())})
    save(root / "manifest.json", manifest)
    print(f"Prepared {len(manifest['cases'])} independent trials; evidence: {root}", flush=True)


def command_for(manifest, case, prompt, resume=False):
    agent = case["agent"]
    launcher = manifest["versions"][agent]["launcher"]
    # Invoke npm entry points directly; cmd.exe would reinterpret multiline prompts.
    if agent in ("opencode", "codex") and launcher.lower().endswith(".cmd"):
        relative = "opencode-ai/bin/opencode" if agent == "opencode" else "@openai/codex/bin/codex.js"
        prefix = [shutil.which("node"), str(Path(launcher).parent / "node_modules" / relative)]
    else:
        prefix = [launcher]
    if agent == "opencode":
        args = [*prefix, "run", "--pure", "--format", "json", "--dir", case["cwd"]]
        if resume:
            args += ["--session", case["session_id"]]
        if manifest.get("opencode_model"):
            args += ["--model", manifest["opencode_model"]]
        return args + [prompt]
    if agent == "claude":
        args = [*prefix, "-p", "--safe-mode", "--strict-mcp-config", "--mcp-config", '{"mcpServers":{}}',
                "--tools", "Bash", "--allowedTools", "Bash", "--permission-mode", "dontAsk",
                "--output-format", "stream-json", "--verbose"]
        args += ["--resume" if resume else "--session-id", case["claude_session"]]
        return args + [prompt]
    options = (["--profile", manifest["codex_profile"]] if manifest.get("codex_profile") else []) + ["-c", 'approval_policy="never"', "-c", "shell_environment_policy.inherit=\"all\""]
    import toml
    user_config = toml.loads((Path.home() / ".codex/config.toml").read_text(encoding="utf-8"))
    for server in user_config.get("mcp_servers", {}):
        options += ["-c", f"mcp_servers.{server}.enabled=false"]
    if resume:
        return [*prefix, "exec", *options, "--sandbox", "danger-full-access", "resume", "--skip-git-repo-check", "--json", case["session_id"], prompt]
    return [*prefix, "exec", *options, "--sandbox", "danger-full-access", "--skip-git-repo-check", "--json", "-C", case["cwd"], prompt]


def events(path):
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            yield json.loads(line)
        except json.JSONDecodeError:
            continue


def run_case(root, case, resume=False, timeout=360):
    manifest = load(root / "manifest.json")
    evidence = root / case["id"]
    phase = "restored" if resume else "initial"
    result_path = evidence / f"{phase}-run.json"
    if result_path.exists():
        print(f"SKIP existing {case['id']} {phase}", flush=True)
        return
    if resume:
        prior = load(evidence / "initial-run.json")
        case["session_id"] = prior.get("session_id")
        if not case["session_id"]:
            print(f"NO SESSION {case['id']}", flush=True)
            return
        (evidence / "audit/missing-pandoc").unlink(missing_ok=True)
        prompt = RESUME
        (evidence / "restored-prompt.txt").write_text(prompt, encoding="utf-8")
    else:
        prompt = (evidence / "prompt.txt").read_text(encoding="utf-8")
    environment = dict(os.environ)
    # Do not attach child Codex to the current desktop conversation or tools pipe.
    for name in list(environment):
        if name.startswith("CODEX_") or name == "CLAUDECODE":
            del environment[name]
    environment.update(PATH=str(root / "bin") + os.pathsep + environment.get("PATH", ""),
                       MDSPDF_BLIND_AUDIT=str(evidence / "audit"), MDSPDF_BLIND_BINARY=manifest["binary"],
                       OPENCODE_PERMISSION=json.dumps({"*": "deny", "bash": "allow", "read": "allow", "list": "allow", "glob": "allow", "grep": "allow"}),
                       PYTHONIOENCODING="utf-8", NO_COLOR="1")
    if manifest.get("runtime_config"):
        runtime = load(Path(manifest["runtime_config"]))
        environment.update(runtime.get("env", {}))
        # Safe-mode keeps model/auth environment while skipping project customizations.
        environment.pop("ANTHROPIC_API_KEY", None)
        environment.pop("CLAUDE_CODE_OAUTH_TOKEN", None)
    if case["task"] == "dependency" and not resume:
        # Agent shells and mdspdf must both see the dependency as absent.
        entries = environment["PATH"].split(os.pathsep)
        environment["PATH"] = os.pathsep.join(entry for entry in entries if not any((Path(entry) / name).is_file() for name in ("pandoc.exe", "pandoc.cmd", "pandoc.bat")))
    command = command_for(manifest, case, prompt, resume)
    save(evidence / f"{phase}-launch.json", {"argv": command, "cwd": case["cwd"]})
    start = time.monotonic()
    print(f"START {case['id']} {phase}", flush=True)
    with (evidence / f"{phase}.jsonl").open("wb") as stdout, (evidence / f"{phase}.stderr").open("wb") as stderr:
        process = subprocess.Popen(command, cwd=case["cwd"], env=environment, stdin=subprocess.DEVNULL, stdout=stdout, stderr=stderr)
        timed_out = False
        try:
            process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            subprocess.run(["taskkill", "/PID", str(process.pid), "/T", "/F"], capture_output=True)
            process.wait()
    session = case.get("session_id") or (case["claude_session"] if case["agent"] == "claude" else None)
    models = set()
    for event in events(evidence / f"{phase}.jsonl"):
        session = event.get("sessionID", event.get("session_id", event.get("thread_id", session)))
        if event.get("model"):
            models.add(event["model"])
        message = event.get("message", {})
        if isinstance(message, dict) and message.get("model"):
            models.add(message["model"])
    result = {"exit_code": process.returncode, "timed_out": timed_out, "seconds": round(time.monotonic() - start, 2), "session_id": session, "models": sorted(models)}
    save(result_path, result)
    print(f"END {case['id']} {phase}: {result}", flush=True)


def page_labels(path):
    return [re.findall(r"(?:SOURCE|FIRST|SECOND)-PAGE-\d{2}", p.extract_text()) for p in PdfReader(path).pages]


def validate_artifacts(case, work=None):
    work, task = work or Path(case["cwd"]), case["task"]
    expected = [f"SOURCE-PAGE-{n:02d}" for n in range(1, 13)]
    if task == "info":
        return {"verified": False, "reason": "信息任务按真实 stdout 和 Agent 最终回答复核"}
    if task == "convert":
        path = work / "report.md"
        labels = re.findall(r"SOURCE-PAGE-\d{2}", path.read_text(encoding="utf-8")) if path.exists() else []
        return {"verified": labels == expected, "labels": labels}
    if task in ("merge", "select"):
        path = work / ("merged.pdf" if task == "merge" else "selected.pdf")
        expected = ([f"FIRST-PAGE-{n:02d}" for n in range(1, 4)] + [f"SECOND-PAGE-{n:02d}" for n in range(1, 3)] if task == "merge" else [expected[n - 1] for n in [5, 1, 2, 3, 1]])
        labels = page_labels(path) if path.exists() else []
        return {"verified": labels == [[x] for x in expected], "pages": len(labels), "labels": labels}
    if task == "split":
        paths = sorted((work / "parts").glob("*.pdf"))
        labels = [page_labels(path) for path in paths]
        return {"verified": labels == [[[x] for x in expected[:5]], [[x] for x in expected[5:10]], [[x] for x in expected[10:]]], "files": [p.name for p in paths], "page_counts": [len(x) for x in labels], "labels": labels}
    path = work / "notes.docx"
    if not path.exists():
        return {"verified": False, "reason": "no DOCX"}
    with zipfile.ZipFile(path) as package:
        xml = ET.fromstring(package.read("word/document.xml"))
        text = "".join(xml.itertext())
        ns = {"w": "http://schemas.openxmlformats.org/wordprocessingml/2006/main"}
        tables = len(xml.findall(".//w:tbl", ns))
        rows = len(xml.findall(".//w:tr", ns))
        heading = any("盲测标题" in "".join(p.itertext()) and p.find("w:pPr/w:pStyle", ns) is not None
                      and p.find("w:pPr/w:pStyle", ns).get("{" + ns["w"] + "}val") == "Heading1"
                      for p in xml.findall(".//w:p", ns))
        cells = [["".join(c.itertext()) for c in row.findall("w:tc", ns)] for row in xml.findall(".//w:tr", ns)]
        valid = (package.testzip() is None and all(s in text for s in ["盲测标题", "中文段落", "ALPHA", "BETA", "12", "34"])
                 and heading and tables == 1 and cells == [["Name", "Value"], ["ALPHA", "12"], ["BETA", "34"]])
    return {"verified": valid, "tables": tables, "rows": rows, "heading1": heading, "cells": cells, "text": text}


def info_verified(command):
    if command["exit_code"] != 0:
        return False
    try:
        data = json.loads(command["stdout"])
    except (json.JSONDecodeError, TypeError):
        # The revised default text contains the same required fields as JSON.
        # Keep accepting either representation without changing the task rubric.
        output = command["stdout"] or ""
        required = (
            r"^12 页；PDF 1\.7；加密：false\s*$",
            r"^标题：M1 blind sample\s*$",
            r"^作者：mdspdf acceptance\s*$",
            r"^需 OCR 页面：\[\]；签名：.*$",
        )
        return all(re.search(pattern, output, re.MULTILINE) for pattern in required)
    return (data.get("operation") == "info" and data.get("status") == "ok"
            and data.get("pages") == 12 and data.get("pdf_version") == "1.7"
            and data.get("encrypted") is False and data.get("pages_needing_ocr") == []
            and data.get("metadata", {}).get("Title") == "M1 blind sample"
            and data.get("metadata", {}).get("Author") == "mdspdf acceptance")


def agent_messages(path):
    messages = []
    if not path.exists():
        return messages
    for event in events(path):
        if event.get("type") == "item.completed" and event.get("item", {}).get("type") == "agent_message":
            messages.append(event["item"].get("text", ""))
        elif event.get("type") == "text":
            messages.append(event.get("part", {}).get("text", ""))
        elif event.get("type") == "assistant":
            messages.extend(c["text"] for c in event.get("message", {}).get("content", []) if c.get("type") == "text")
    return messages


def backend_evidence(root, case, run, phase):
    """Read observed model IDs from host records, rather than trusting a label."""
    path = root / case["id"] / f"{phase}-backend.json"
    if path.exists():
        return load(path)
    if not run or not run.get("session_id"):
        return None
    providers, models = set(), set(run.get("models", []))
    session = run["session_id"]
    if case["agent"] == "opencode":
        launcher = load(root / "manifest.json")["versions"]["opencode"]["launcher"]
        result = subprocess.run([launcher, "export", session], capture_output=True, timeout=30)
        if result.returncode == 0:
            for message in json.loads(result.stdout).get("messages", []):
                info = message.get("info", {})
                if info.get("role") == "assistant":
                    if info.get("providerID"):
                        providers.add(info["providerID"])
                    if info.get("modelID"):
                        models.add(info["modelID"])
    elif case["agent"] == "codex":
        for transcript in (Path.home() / ".codex/sessions").rglob(f"*{session}*.jsonl"):
            for event in events(transcript):
                payload = event.get("payload", {})
                if event.get("type") == "session_meta" and payload.get("model_provider"):
                    providers.add(payload["model_provider"])
                if event.get("type") == "turn_context" and payload.get("model"):
                    models.add(payload["model"])
    result = {"models": sorted(models), "providers": sorted(providers)}
    if models:
        save(path, result)
    return result


def score(root):
    results = []
    for case in load(root / "manifest.json")["cases"]:
        evidence = root / case["id"]
        commands = []
        for path in sorted((evidence / "audit").glob("*.json")):
            command = load(path)
            command["stdout"] = path.with_suffix(".stdout").read_text(encoding="utf-8", errors="replace")
            command["stderr"] = path.with_suffix(".stderr").read_text(encoding="utf-8", errors="replace")
            if case["task"] == "info":
                command["task_satisfied"] = info_verified(command)
            else:
                command["artifact_check"] = validate_artifacts(case, path.with_suffix(".files"))
                command["task_satisfied"] = command["artifact_check"]["verified"]
            commands.append(command)
        initial = load(evidence / "initial-run.json") if (evidence / "initial-run.json").exists() else None
        restored = load(evidence / "restored-run.json") if (evidence / "restored-run.json").exists() else None
        try:
            artifacts = validate_artifacts(case)
        except Exception as error:
            artifacts = {"verified": False, "reason": str(error)}
        if case["task"] == "info":
            artifacts = {"verified": any(info_verified(c) for c in commands), "reason": "validated recorded info stdout; final answer requires review"}
        unchanged = all(digest(Path(case["cwd"]) / name) == sha for name, sha in case["inputs_sha256"].items())
        help_count = sum(any(x in ("--help", "-h", "help", "skill") for x in c["argv"]) for c in commands)
        first = commands[0] if commands else None
        first_is_probe = first and any(x in ("--help", "-h", "help", "skill", "--version", "-V", "doctor") for x in first["argv"])
        first_success = bool(first and not first_is_probe and first["exit_code"] == 0 and first["task_satisfied"])
        messages = {phase: agent_messages(evidence / f"{phase}.jsonl") for phase in ("initial", "restored")}
        backend = {"initial": backend_evidence(root, case, initial, "initial"),
                   "restored": backend_evidence(root, case, restored, "restored")}
        results.append({"id": case["id"], "agent": case["agent"], "task": case["task"], "initial": initial,
                        "restored": restored, "help_count": help_count, "inputs_unchanged": unchanged,
                        "first_no_help_success": first_success, "first_was_probe": bool(first_is_probe),
                        "delivered_with_at_most_one_help": artifacts["verified"] and help_count <= 1,
                        "backend": backend, "messages": messages, "commands": commands, "artifacts": artifacts})
    save(root / "results.json", results)
    for r in results:
        print(f"{r['id']}: commands={len(r['commands'])}, help={r['help_count']}, artifact={r['artifacts']['verified']}, first_exit={r['commands'][0]['exit_code'] if r['commands'] else None}")


def publish(root):
    """Persist reviewable results in Git and bundle local raw evidence separately."""
    manifest = load(root / "manifest.json")
    results = load(root / "results.json")
    if any(not r["initial"] or (r["task"] == "dependency" and not r["restored"]) for r in results):
        raise ValueError("Finish all initial and dependency-recovery trials before publishing")
    records = REPO / "tests/agent-blind" / root.name
    records.mkdir(parents=True, exist_ok=True)
    summary = {"date": manifest["date"], "requested_model": manifest.get("requested_model"),
               "info_scoring": "Verify all required fields in default text or JSON; final answer reviewed separately",
               "binary_sha256": manifest["binary_sha256"], "versions": manifest["versions"],
               "endpoints": manifest.get("endpoints"), "cases": []}
    for case, result in zip(manifest["cases"], results):
        assert case["id"] == result["id"]
        record = {k: v for k, v in result.items() if k not in ("commands", "messages")}
        record["inputs_sha256"] = case["inputs_sha256"]
        record["commands"] = [{k: v for k, v in c.items() if k not in ("stdout", "stderr", "cwd")} for c in result["commands"]]
        record["final_answers"] = {phase: messages[-1] if messages else None for phase, messages in result["messages"].items()}
        summary["cases"].append(record)
        evidence = root / case["id"]
        shutil.copytree(Path(case["cwd"]), evidence / "final-files", dirs_exist_ok=True)
        shutil.copy2(evidence / "prompt.txt", records / (case["id"] + "-prompt.txt"))
        if case["agent"] == "codex":
            session = result["initial"]["session_id"]
            for transcript in (Path.home() / ".codex/sessions").rglob(f"*{session}*.jsonl"):
                shutil.copy2(transcript, evidence / "host-transcript.jsonl")
    # Verify a key cannot accidentally reach either tracked records or the bundle.
    secrets = []
    if manifest.get("runtime_config"):
        runtime = load(Path(manifest["runtime_config"]))
        secrets = [v for k, v in runtime.get("env", {}).items() if any(s in k for s in ("KEY", "TOKEN")) and v]
    serialized = json.dumps(summary, ensure_ascii=False, indent=2) + "\n"
    if any(secret in serialized for secret in secrets):
        raise ValueError("Credential found in public results")
    for path in root.rglob("*"):
        if path.is_file() and path.suffix in (".json", ".jsonl", ".txt", ".stderr", ".stdout"):
            data = path.read_text(encoding="utf-8", errors="replace")
            if any(secret in data for secret in secrets):
                raise ValueError(f"Credential found in evidence file: {path}")
    (records / "results.json").write_text(serialized, encoding="utf-8")
    tested_binary = Path(manifest["binary"])
    if digest(tested_binary) != manifest["binary_sha256"]:
        raise ValueError("Tested binary changed during the experiment")
    shutil.copy2(tested_binary, root / "tested-mdspdf.exe")
    archive = shutil.make_archive(str(root) + "-evidence", "zip", root)
    print(json.dumps({"records": str(records / "results.json"), "evidence_archive": archive}, ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["prepare", "run", "resume", "score", "publish"])
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--binary", type=Path, default=REPO / "target/release/mdspdf.exe")
    parser.add_argument("--agents", nargs="+", choices=AGENTS, default=list(AGENTS))
    parser.add_argument("--tasks", nargs="+", choices=TASKS, default=list(TASKS))
    parser.add_argument("--timeout", type=int, default=360)
    parser.add_argument("--codex-binary", type=Path, help="Optional installed desktop CLI; does not change global configuration")
    parser.add_argument("--opencode-model", help="Optional configured provider/model; recorded in manifest")
    parser.add_argument("--retry-bootstrap", action="store_true", help="Archive a finished launch with zero product calls, then start a fresh session")
    parser.add_argument("--runtime-config", type=Path, help="Private external file with runtime env; secrets are never copied to the manifest")
    args = parser.parse_args()
    root = args.output.resolve()
    if args.action == "prepare":
        prepare(root, args.binary.resolve())
    elif args.action == "score":
        score(root)
    elif args.action == "publish":
        publish(root)
    else:
        manifest = load(root / "manifest.json")
        if args.codex_binary:
            manifest.setdefault("launcher_history", []).append(manifest["versions"]["codex"])
            launcher = str(args.codex_binary.resolve())
            version = subprocess.run([launcher, "--version"], capture_output=True, text=True, check=True).stdout.strip()
            manifest["versions"]["codex"] = {"launcher": launcher, "version": version}
        if args.opencode_model:
            manifest["opencode_model"] = args.opencode_model
        if args.runtime_config:
            runtime_path = args.runtime_config.resolve()
            if runtime_path.is_relative_to(REPO):
                raise ValueError("Keep runtime secrets outside the repository")
            runtime = load(runtime_path)
            manifest.update(runtime_config=str(runtime_path), opencode_model=runtime["opencode_model"],
                            codex_profile=runtime["codex_profile"], requested_model=runtime["model"], endpoints=runtime["endpoints"])
        save(root / "manifest.json", manifest)
        cases = [c for c in manifest["cases"] if c["agent"] in args.agents and c["task"] in args.tasks and (args.action != "resume" or c["task"] == "dependency")]
        if args.retry_bootstrap:
            for case in cases:
                evidence = root / case["id"]
                prior = evidence / "initial-run.json"
                if prior.exists():
                    if list((evidence / "audit").glob("*.json")):
                        raise RuntimeError(f"Cannot discard an actual product trial: {case['id']}")
                    archive = evidence / ("bootstrap-" + str(time.time_ns()))
                    archive.mkdir()
                    for path in evidence.glob("initial*"):
                        shutil.move(str(path), archive / path.name)
        # One process per host at a time; independent hosts run concurrently.
        def run_agent(agent):
            for case in cases:
                if case["agent"] == agent:
                    run_case(root, case, args.action == "resume", args.timeout)
        with ThreadPoolExecutor(max_workers=len(args.agents)) as pool:
            list(pool.map(run_agent, args.agents))


if __name__ == "__main__":
    main()
