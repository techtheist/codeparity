pub(super) fn action(rule: &str) -> &'static str {
    match rule {
        "doc-link-missing" | "doc-path-missing" | "agent-include-missing" => {
            "Resolve the path from the guide or include base. Check generated targets before updating it."
        }
        "agent-empty-glob" => {
            "Check the workspace root, ignored files and pattern syntax before changing the rule scope."
        }
        "agent-tool-conflict" => {
            "Confirm which tool permissions apply to each client and directory."
        }
        "agent-lockfile" => {
            "Check the workspace lockfile and intended package manager before revising the instruction."
        }
        "cli-undocumented-flag" | "cli-undocumented-subcommand" | "cli-undocumented-value" => {
            "Verify the public CLI surface and update the reference if this list should be complete."
        }
        "guide-http-path" | "http-route-undocumented" => {
            "Check the API version, router mounts and public endpoint list before updating the reference."
        }
        "python-doc-param-missing"
        | "python-doc-return-missing"
        | "python-doc-return-extra"
        | "python-doc-yield-missing"
        | "python-doc-yield-extra"
        | "python-doc-yield-type"
        | "python-doc-raises-missing" => {
            "Check the public signature and reachable outcomes before updating the docstring sections."
        }
        "doc-heading-reference" | "doc-owner-target" => {
            "Check the intended document, anchor and revision. Update the link if the target moved."
        }
        "doc-owner-mixed" | "doc-owner-change" => {
            "Check the annotated source region against the linked guide and confirm which changes need documentation."
        }
        "guide-list-count" => "Count the listed items and check whether the list is complete.",
        "guide-script-path" => {
            "Check the example's working directory and whether a build generates the script."
        }
        "doc-symbol-removed" => {
            "Compare the base declaration with current exports and verify the documented name."
        }
        "agent-instruction-conflict" | "agent-ci-command" => {
            "Confirm the directory, task and intended package manager for each instruction and workflow."
        }
        "env-no-consumer" | "env-detached-reader" => {
            "Check dynamic lookups, other entry points and deployment settings before retiring a key."
        }
        "python-doc-param-type" | "python-doc-return-type" | "python-doc-raises" => {
            "Verify the public contract against the annotations and reachable exceptions."
        }
        "env-template-key" => {
            "Confirm the environment key and its deployment scope. Keep credentials out of the example."
        }
        "runtime-requirement" | "package-manager" => {
            "Check the intended package, build stage and supported versions before aligning the setup instructions."
        }
        "sdk-import" | "sdk-call-kind" | "sdk-call-arity" | "sdk-argument-type" => {
            "Check the SDK version and entry point, then verify the example against the exported declaration."
        }
        "guide-http-method" | "guide-http-status" | "openapi-success-status" => {
            "Verify the deployed route, method and response overrides against the documented request."
        }
        "doc-line-reference" => {
            "Open the destination at the cited revision. Update the line anchor or pin the historical revision."
        }
        "linked-count" => {
            "Recount the named collection in the linked file and correct the stale count or source."
        }
        "comment-param" | "doc-example-keyword" => {
            "Check the current signature and rename or remove the stale parameter in the docs and examples."
        }
        "python-case-result"
        | "python-sentinel-result"
        | "python-case-exception"
        | "python-exception"
        | "document-case-result" => {
            "Replay the cited input, check the intended return or exception and align the test, guide and implementation."
        }
        "comment-condition"
        | "comment-return-boundary"
        | "python-range-endpoint"
        | "python-compound-condition"
        | "python-state-transition" => {
            "Test the distinguishing input and its nearest valid alternative. Confirm the intended guard and update the stale side."
        }
        "python-order"
        | "python-uniqueness"
        | "python-duplicate-keys"
        | "comment-digest-filter" => {
            "Check the promised output with reversed and repeated inputs and add an assertion for the expected result."
        }
        "python-side-effect" => {
            "Check whether the write is reachable. Test the read-only promise against the original input or file."
        }
        "openapi-query-required"
        | "command-optional"
        | "tauri-arguments"
        | "spring-path"
        | "block-output-name"
        | "schema-field-fallback" => {
            "Check how the caller and framework bind this field. Align the declaration and handler, then test the missing-value case."
        }
        "instruction-test-path"
        | "instruction-step"
        | "python-export-path"
        | "script-export-path"
        | "rust-doc-link"
        | "rust-member" => {
            "Resolve the path or symbol from its intended working directory. Update the reference if the move is confirmed."
        }
        "go-test-diagnostic" => {
            "Align the failure message with the guard and check what the failing assertion prints."
        }
        "mise-test-runner"
        | "package-script"
        | "build-target"
        | "rust-command-conflict"
        | "rust-command-requires"
        | "rust-command-choice"
        | "rust-command-range"
        | "rust-command-flag"
        | "rust-command-subcommand"
        | "mise-python-versions"
        | "go-build-example"
        | "cli-flag"
        | "cli-choice"
        | "cli-help-choices"
        | "cli-serve" => {
            "Compare the documented invocation with the registered command and correct the outdated example or task."
        }
        "python-platform-result" | "python-config-precedence" | "overlay-guard" => {
            "Recreate the stated environment and verify the selected branch before changing the guide or implementation."
        }
        "model-lead" => {
            "Inspect both cited passages and confirm a concrete input and scope before accepting the model suggestion."
        }
        _ => {
            "Check the effective value, units and overrides at the cited sites. Align the stale side and add a regression test."
        }
    }
}
