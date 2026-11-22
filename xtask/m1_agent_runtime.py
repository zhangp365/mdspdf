"""Configure/probe the three local Agent hosts for a shared GLM backend.

Secrets are read from an explicitly supplied file outside the repository.
Never print credentials or include them in the evidence manifest.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
import json
from pathlib import Path
import shutil
import urllib.error
import urllib.request


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def probe(config):
    model, token = config["model"], config["api_key"]
    targets = [
        ("opencode/chat", config["chat_base_url"] + "/chat/completions", {"model": model, "messages": [{"role": "user", "content": "Reply only OK."}], "max_tokens": 64, "reasoning_effort": "low"}, {"Authorization": "Bearer " + token}),
        ("claude/messages", config["anthropic_base_url"] + "/v1/messages", {"model": model, "messages": [{"role": "user", "content": "Reply only OK."}], "max_tokens": 64}, {"x-api-key": token, "anthropic-version": "2023-06-01"}),
        ("codex/responses", config["responses_base_url"] + "/responses", {"model": model, "input": "Reply only OK.", "max_output_tokens": 64, "stream": False}, {"Authorization": "Bearer " + token}),
    ]
    def call(target):
        name, url, body, headers = target
        headers["Content-Type"] = "application/json"
        request = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                data = json.loads(response.read())
                return {"protocol": name, "http": response.status, "model": data.get("model"), "error": data.get("error")}
        except urllib.error.HTTPError as error:
            return {"protocol": name, "http": error.code, "error": error.read().decode(errors="replace").replace(token, "<redacted>")[:400]}
        except (OSError, ValueError) as error:
            return {"protocol": name, "error": str(error).replace(token, "<redacted>")[:400]}
    with ThreadPoolExecutor(max_workers=3) as pool:
        for result in pool.map(call, targets):
            print(json.dumps(result, ensure_ascii=False), flush=True)


def configure(config, directory):
    import toml
    home = Path.home()
    paths = {"opencode": home / ".config/opencode/opencode.json", "opencode_auth": home / ".local/share/opencode/auth.json", "claude": home / ".claude/settings.json", "codex": home / ".codex/config.toml"}
    backup = directory / ("backup-" + datetime.now().strftime("%Y%m%d-%H%M%S"))
    backup.mkdir(parents=True, exist_ok=False)
    for name, path in paths.items():
        if path.exists():
            shutil.copy2(path, backup / (name + path.suffix))
    model, token = config["model"], config["api_key"]
    opencode = json.loads(paths["opencode"].read_text(encoding="utf-8")) if paths["opencode"].exists() else {}
    opencode.setdefault("provider", {})["mdspdf-glm"] = {
        "npm": "@ai-sdk/openai-compatible", "name": "GLM Coding Plan (M1 blind)",
        "api": config["chat_base_url"],
        "options": {"baseURL": config["chat_base_url"], "apiKey": token},
        "models": {model: {"name": "GLM 5.3 Flash", "limit": {"context": 1048576, "output": 16000}}},
    }
    opencode["model"] = "mdspdf-glm/" + model
    if "enabled_providers" in opencode and "mdspdf-glm" not in opencode["enabled_providers"]:
        opencode["enabled_providers"].append("mdspdf-glm")
    write_json(paths["opencode"], opencode)
    auth = json.loads(paths["opencode_auth"].read_text(encoding="utf-8")) if paths["opencode_auth"].exists() else {}
    auth["mdspdf-glm"] = {"type": "api", "key": token}
    write_json(paths["opencode_auth"], auth)
    claude = json.loads(paths["claude"].read_text(encoding="utf-8")) if paths["claude"].exists() else {}
    env = {"ANTHROPIC_BASE_URL": config["anthropic_base_url"], "ANTHROPIC_AUTH_TOKEN": token,
           "ANTHROPIC_MODEL": model, "ANTHROPIC_DEFAULT_OPUS_MODEL": model,
           "ANTHROPIC_DEFAULT_SONNET_MODEL": model, "ANTHROPIC_DEFAULT_HAIKU_MODEL": model,
           "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_TELEMETRY": "1"}
    claude.setdefault("env", {}).update(env)
    claude["model"] = model
    write_json(paths["claude"], claude)
    catalog = directory / "models.json"
    write_json(catalog, {"models": [{
        "slug": model, "display_name": "GLM 5.3 Flash",
        "description": "Shared M1 blind-test backend", "default_reasoning_level": "low",
        "supported_reasoning_levels": [{"effort": "low", "description": "Light reasoning"}, {"effort": "high", "description": "Enhanced reasoning"}],
        "shell_type": "shell_command", "visibility": "list", "supported_in_api": True,
        "priority": 0, "base_instructions": "", "supports_reasoning_summaries": False,
        "default_reasoning_summary": "none", "support_verbosity": False,
        "apply_patch_tool_type": "freeform", "truncation_policy": {"mode": "bytes", "limit": 10000},
        "context_window": 1048576, "effective_context_window_percent": 95,
        "supports_parallel_tool_calls": True, "experimental_supported_tools": [], "input_modalities": ["text"],
    }]})
    codex = toml.loads(paths["codex"].read_text(encoding="utf-8")) if paths["codex"].exists() else {}
    codex.get("profiles", {}).pop("mdspdf_blind", None)
    profile = home / ".codex/mdspdf_blind.config.toml"
    profile.write_text(toml.dumps({"model": model, "model_provider": "mdspdf_glm", "model_reasoning_effort": "low", "model_catalog_json": str(catalog)}), encoding="utf-8")
    codex.setdefault("model_providers", {})["mdspdf_glm"] = {"name": "GLM Coding Plan (M1 blind)", "base_url": config["responses_base_url"], "experimental_bearer_token": token, "wire_api": "responses", "requires_openai_auth": False}
    paths["codex"].write_text(toml.dumps(codex), encoding="utf-8")
    # Explicit environment also works with Claude safe-mode and npm host sessions.
    runtime = {"model": model, "opencode_model": "mdspdf-glm/" + model,
               "endpoints": {k: config[k] for k in ("chat_base_url", "anthropic_base_url", "responses_base_url")},
               "codex_profile": "mdspdf_blind", "env": env}
    write_json(directory / "runtime.json", runtime)
    print(json.dumps({"configured": {k: str(v) for k, v in paths.items()}, "model": model, "backup": str(backup), "runtime": str(directory / "runtime.json")}, ensure_ascii=False))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["probe", "configure"])
    parser.add_argument("--credentials", type=Path, required=True)
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    credentials = args.credentials.resolve()
    if credentials.is_relative_to(repo):
        raise ValueError("Keep credentials outside the repository")
    config = json.loads(credentials.read_text(encoding="utf-8"))
    if args.action == "probe":
        probe(config)
    else:
        configure(config, credentials.parent)


if __name__ == "__main__":
    main()
