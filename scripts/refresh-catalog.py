#!/usr/bin/env python3
"""Convert published pi-ai provider data into tack's embedded chat catalog.

Usage:
    python3 scripts/refresh-catalog.py /path/to/package/dist/providers/data

The input is the `dist/providers/data` directory from an npm-packed
`@earendil-works/pi-ai` release. Only chat models on APIs implemented by tack
are emitted. Classifier/image models and providers requiring a new protocol
(e.g. Google Interactions) are reported and skipped, never silently renamed.
"""

from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

SUPPORTED_CHAT_APIS = {
    "anthropic-messages",
    "azure-openai-responses",
    "bedrock-converse-stream",
    "google-generative-ai",
    "google-vertex",
    "mistral-conversations",
    "openai-codex-responses",
    "openai-completions",
    "openai-responses",
    "pi-messages",
}


def convert(data_dir: Path, previous: dict) -> tuple[dict, Counter]:
    catalog = {}
    skipped = Counter()
    for source in sorted(data_dir.glob("*.json")):
        if source.name.startswith("."):
            continue
        provider = source.stem
        groups = json.loads(source.read_text())
        models = []
        for group in groups.values():
            for model in group.values():
                model_type = model.get("type", "chat")
                api = model["api"]
                if model_type != "chat":
                    skipped[f"{model_type} models"] += 1
                    continue
                if api not in SUPPORTED_CHAT_APIS:
                    skipped[f"unsupported API {api}"] += 1
                    continue
                item = dict(model)
                item.pop("type", None)
                if api == "openai-completions":
                    compat = dict(item.get("compat") or {})
                    # Tack deliberately makes this explicit for every
                    # completions model: unknown hosts must not inherit strict
                    # constrained sampling accidentally.
                    compat.setdefault("supportsStrictMode", False)
                    item["compat"] = compat
                models.append(item)
        if not models:
            if provider == "google-ai-ultra":
                skipped["Google Interactions providers"] += 1
            continue
        models.sort(key=lambda model: (model["id"], model["api"]))
        api = previous.get(provider, {}).get("api")
        if not api:
            api = models[0]["api"]
        catalog[provider] = {"api": api, "models": models}
    return dict(sorted(catalog.items())), skipped


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("data_dir", type=Path, help="pi-ai dist/providers/data directory")
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("crates/tack-ai/catalog.json"),
        help="catalog to replace (also supplies previous provider API defaults)",
    )
    args = parser.parse_args()
    previous = (
        json.loads(args.output.read_text()) if args.output.exists() else {}
    )
    catalog, skipped = convert(args.data_dir, previous)
    args.output.write_text(
        json.dumps(catalog, ensure_ascii=False, separators=(",", ":")) + "\n"
    )
    model_count = sum(len(provider["models"]) for provider in catalog.values())
    print(f"wrote {model_count} chat models across {len(catalog)} providers to {args.output}")
    for reason, count in sorted(skipped.items()):
        print(f"skipped {count} {reason}")


if __name__ == "__main__":
    main()
