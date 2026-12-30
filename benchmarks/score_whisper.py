#!/usr/bin/env python3
"""Score whisper.cpp JSON output against ground-truth text and verify audionia-sync schema."""

from __future__ import annotations

import json
import re
import sys
import wave
from pathlib import Path
from typing import Any

WORD_RE = re.compile(r"[^\W_]+", re.UNICODE)


def tokenize(text: str, fold_yo: bool = False) -> list[str]:
    lowered = text.lower()
    if fold_yo:
        lowered = lowered.replace("ё", "е")
    return WORD_RE.findall(lowered)


def levenshtein_distance(ref: list[str], hyp: list[str]) -> int:
    if not ref:
        return len(hyp)
    if not hyp:
        return len(ref)
    prev = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, start=1):
        curr = [i] + [0] * len(hyp)
        for j, h in enumerate(hyp, start=1):
            cost = 0 if r == h else 1
            curr[j] = min(
                prev[j] + 1,       # deletion
                curr[j - 1] + 1,   # insertion
                prev[j - 1] + cost # substitution
            )
        prev = curr
    return prev[-1]


def wav_duration_seconds(path: Path) -> float:
    with wave.open(str(path), "rb") as wf:
        frames = wf.getnframes()
        rate = wf.getframerate()
        return frames / float(rate) if rate > 0 else 0.0


def verify_audionia_schema(payload: Any) -> dict[str, Any]:
    errors: list[str] = []
    if not isinstance(payload, dict):
        return {"compatible": False, "errors": ["root JSON value is not an object"], "segment_count": 0}
    transcription = payload.get("transcription")
    if not isinstance(transcription, list):
        return {"compatible": False, "errors": ["missing or non-array 'transcription' field"], "segment_count": 0}

    segments_summary: list[dict[str, Any]] = []
    for idx, seg in enumerate(transcription):
        if not isinstance(seg, dict):
            errors.append(f"transcription[{idx}] is not an object")
            continue
        offsets = seg.get("offsets")
        if not isinstance(offsets, dict):
            errors.append(f"transcription[{idx}].offsets missing or not an object")
            continue
        o_from = offsets.get("from")
        o_to = offsets.get("to")
        text = seg.get("text")
        if not isinstance(o_from, int) or isinstance(o_from, bool) or o_from < 0:
            errors.append(f"transcription[{idx}].offsets.from is not a non-negative integer: {o_from!r}")
        if not isinstance(o_to, int) or isinstance(o_to, bool) or o_to < 0:
            errors.append(f"transcription[{idx}].offsets.to is not a non-negative integer: {o_to!r}")
        if not isinstance(text, str):
            errors.append(f"transcription[{idx}].text is not a string: {text!r}")
        if isinstance(o_from, int) and isinstance(o_to, int) and o_to < o_from:
            errors.append(f"transcription[{idx}].offsets.to ({o_to}) < from ({o_from})")

        if isinstance(o_from, int) and isinstance(o_to, int) and isinstance(text, str):
            trimmed = text.strip()
            if trimmed:
                segments_summary.append({
                    "from_ms": o_from,
                    "to_ms": o_to,
                    "duration_ms": o_to - o_from,
                    "text": trimmed,
                })

    has_top_level_confidence = any(
        isinstance(seg, dict) and ("confidence" in seg or "avg_logprob" in seg or "prob" in seg)
        for seg in transcription
    )
    return {
        "compatible": len(errors) == 0,
        "errors": errors,
        "segment_count": len(segments_summary),
        "has_per_segment_confidence": has_top_level_confidence,
        "has_result_language": isinstance(payload.get("result"), dict) and "language" in payload["result"],
        "detected_language": payload.get("result", {}).get("language") if isinstance(payload.get("result"), dict) else None,
        "segments": segments_summary,
        "top_level_keys": sorted(payload.keys()),
    }


def score_run(json_path: Path, wav_path: Path, ref_text: str) -> dict[str, Any]:
    raw_text = json_path.read_text(encoding="utf-8")
    payload = json.loads(raw_text)
    schema = verify_audionia_schema(payload)

    hyp_text = " ".join(s["text"] for s in schema["segments"]).strip()
    ref_tokens = tokenize(ref_text, fold_yo=False)
    hyp_tokens = tokenize(hyp_text, fold_yo=False)

    ref_set = set(ref_tokens)
    hyp_set = set(hyp_tokens)
    union = ref_set | hyp_set
    jaccard = len(ref_set & hyp_set) / len(union) if union else 1.0

    dist = levenshtein_distance(ref_tokens, hyp_tokens)
    wer = dist / len(ref_tokens) if ref_tokens else 0.0

    ref_tokens_folded = tokenize(ref_text, fold_yo=True)
    hyp_tokens_folded = tokenize(hyp_text, fold_yo=True)
    dist_folded = levenshtein_distance(ref_tokens_folded, hyp_tokens_folded)
    wer_folded = dist_folded / len(ref_tokens_folded) if ref_tokens_folded else 0.0
    ref_set_f = set(ref_tokens_folded)
    hyp_set_f = set(hyp_tokens_folded)
    union_f = ref_set_f | hyp_set_f
    jaccard_folded = len(ref_set_f & hyp_set_f) / len(union_f) if union_f else 1.0

    return {
        "audio_duration_s": round(wav_duration_seconds(wav_path), 3),
        "hypothesis_text": hyp_text,
        "reference_word_count": len(ref_tokens),
        "hypothesis_word_count": len(hyp_tokens),
        "jaccard_similarity": round(jaccard, 4),
        "wer": round(wer, 4),
        "word_accuracy_approx": round(max(0.0, 1.0 - wer), 4),
        "levenshtein_edits": dist,
        "yo_folded": {
            "jaccard_similarity": round(jaccard_folded, 4),
            "wer": round(wer_folded, 4),
            "word_accuracy_approx": round(max(0.0, 1.0 - wer_folded), 4),
            "levenshtein_edits": dist_folded,
        },
        "schema_check": schema,
    }


def main() -> int:
    if len(sys.argv) != 4:
        print("usage: score_whisper.py <whisper_json> <wav_path> <ref_txt>", file=sys.stderr)
        return 2
    json_path = Path(sys.argv[1])
    wav_path = Path(sys.argv[2])
    ref_text = Path(sys.argv[3]).read_text(encoding="utf-8")
    result = score_run(json_path, wav_path, ref_text)
    print(json.dumps(result, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
