"""Check the distribution boundary without publishing or signing anything."""
import json
from pathlib import Path
import re
import unittest

WORKFLOWS = Path(__file__).resolve().parents[2] / ".github" / "workflows"


class ReleaseTests(unittest.TestCase):
    def test_only_signed_draft_assets_can_reach_publication(self):
        for path in WORKFLOWS.glob("*.yml"):
            for action in re.findall(r"uses:\s+([^\s]+)", path.read_text()):
                if not action.startswith("./"):
                    self.assertRegex(action, r"@[0-9a-f]{40}$")
        draft = (WORKFLOWS / "draft-release.yml").read_text()
        publish = (WORKFLOWS / "release.yml").read_text()
        self.assertLess(draft.index("package.cjs npm"), draft.index("actions/attest@"))
        self.assertLess(draft.index("actions/attest@"), draft.index("gh release create"))
        self.assertIn('gh release create "$TAG" "target/distribution/$TAG/"* --draft', draft)
        self.assertNotIn("npm publish ", draft)
        self.assertNotIn("gh release upload", publish)
        self.assertNotIn("contents: write", publish)
        for line in (draft + publish).splitlines():
            if line.strip().startswith("[["):
                self.assertTrue(line.endswith("|| exit 1"), line)
        self.assertLess(publish.index("gh attestation verify"), publish.index("npm publish "))
        self.assertIn('--source-digest "$GITHUB_SHA"', publish)
        self.assertIn('--signer-workflow "$GITHUB_REPOSITORY/.github/workflows/draft-release.yml"', publish)

    def test_readme_totals_match_versioned_aggregates(self):
        folder = WORKFLOWS.parents[1] / "eval"
        guide = (folder / "README.md").read_text()
        metrics = ("selected", "complete", "skipped", "incomplete", "compared", "flagged", "gone_on_edit")
        for suite in ("Default", "Full"):
            path = folder / "baselines" / f"v0.1.1-{suite.lower()}.json"
            report = json.loads(path.read_text())
            self.assertNotIn("details", report)
            totals = [sum(row[key] for row in report["summary"].values()) for key in metrics]
            self.assertIn("| " + suite + " | " + " | ".join(f"{n:,}" for n in totals) + " |", guide)
