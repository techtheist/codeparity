"""Offline extractive QA baseline. Reuse frozen reports to hold retrieval fixed."""
import json
import argparse
import os
from pathlib import Path

import propose as extract

os.environ.update(HF_HUB_OFFLINE="1", TOKENIZERS_PARALLELISM="false")


def predict(texts, folder):
    import torch
    from transformers import BertTokenizer, BertForQuestionAnswering

    torch.set_num_threads(4)
    tokenizer = BertTokenizer.from_pretrained(folder, local_files_only=True)
    model = BertForQuestionAnswering.from_pretrained(
        folder, local_files_only=True, use_safetensors=True
    ).eval()

    def ask(questions):
        answers = []
        for i in range(0, len(texts), 12):
            chunk = texts[i:i+12]
            batch = tokenizer(questions[i:i+12], chunk, padding=True, truncation="only_second",
                              max_length=384, return_offsets_mapping=True, return_tensors="pt")
            offsets = batch.pop("offset_mapping")
            with torch.inference_mode():
                out = model(**batch)
            for j, text in enumerate(chunk):
                start, end = out.start_logits[j], out.end_logits[j]
                context = torch.tensor([s == 1 for s in batch.sequence_ids(j)])
                pos = torch.arange(len(start))
                width = pos[None, :] - pos[:, None]
                valid = context[:, None] & context[None, :] & (width >= 0) & (width < 48)
                scores = (start[:, None]+end[None, :]).masked_fill(~valid, -torch.inf)
                a, b = divmod(int(scores.argmax()), len(start))
                margin = float(scores[a, b] - start[0] - end[0])
                ans = extract.span(text, int(offsets[j, a, 0]), int(offsets[j, b, 1]))
                answers.append(ans if margin > 0 else None)
        return answers

    conditions = ask(["Under what condition does this happen?"]*len(texts))
    outcomes = ask(["What happens when " + c["text"] + "?" if c else "What happens?"
                    for c in conditions])
    return [dict(condition=c, outcome=o, source="qa") for c, o in zip(conditions, outcomes, strict=True)]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("model", type=Path)
    p.add_argument("reports", type=Path, nargs="+")
    args = p.parse_args()
    texts = list(dict.fromkeys(q["text"] for path in args.reports
                               for q in json.loads(path.read_text())["claims"]))
    print(json.dumps(dict(zip(texts, predict(texts, args.model), strict=True)), ensure_ascii=False))
