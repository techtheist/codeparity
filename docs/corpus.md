# Using the development corpus

The CLI needs no corpus for scans, reviews or MCP. To reproduce the multilingual evaluation, follow the [setup and offline checks](../eval/corpus/README.md#reproduce-the-development-corpus). The [protocol](../eval/corpus/README.md) explains what the labels establish and lists the [sources and usage limits](../eval/corpus/README.md#sources-and-use).

Keep downloaded material and generated files under `data/` on your own machine. The build regenerates `data/processed/`, including `inventory.json`. Save independent judgments under `data/reviews/`. Keep the noncommercial XNLI subset separate and avoid treating development examples or generated tests as independent evidence.
