# Branch inventory

Measured 2027-01-02 against origin/main. Classification: merged-rebase, merged-squash, duplicate-history, unmerged-content, release.

Rules: plus=0 from git cherry is merged-rebase; a merged PR head whose mergeCommit tree equals the branch tree is merged-squash; a tree-equal branch that is neither is duplicate-history; a release name is release; anything else is unmerged-content.

| Repo | Branch | origin/main only | branch only | tree vs origin/main | classification |
|---|---|---|---|---|---|
| arrowlane | linux-only | 8 | 6 | differs | merged-rebase |
| arrowlane | feat/contract-matrix | 14 | 6 | differs | merged-rebase |
| arrowlane | docs-trim | 29 | 15 | differs | merged-rebase |
| arrowlane-cpp | linux-only | 1 | 9 | equal | merged-squash |
| arrowlane-cpp | cpp23-formatting | 2 | 11 | differs | merged-squash |
| arrowlane-cpp | docs-trim | 7 | 12 | differs | merged-squash |
| arrowlane-c23 | security-baseline | 1 | 2 | equal | merged-squash |
| arrowlane-c23 | docs-trim | 2 | 8 | equal | duplicate-history |
| arrowlane-c23 | ftlc-build | 2 | 3 | differs | unmerged-content |
| arrowlane-rust | linux-only | 2 | 2 | equal | merged-rebase |
| arrowlane-rust | chore/dependency-hygiene | 4 | 2 | differs | merged-rebase |
| arrowlane-rust | security-baseline | 7 | 3 | differs | merged-rebase |
| arrowlane-rust | docs-trim | 10 | 5 | differs | merged-rebase |
| arrowlane-zig | linux-only | 4 | 4 | equal | merged-rebase |
| arrowlane-zig | security-baseline | 6 | 2 | differs | merged-rebase |
| arrowlane-zig | docs-trim | 18 | 14 | differs | merged-rebase |
| arrowlane-zig | release/0.3.1 | 18 | 9 | differs | release |
