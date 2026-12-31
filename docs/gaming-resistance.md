# How hard is a serum score to game?

**Short answer:** a serum score is most trustworthy when the battery is your own, the judge is
from a different model family than the candidates, and the scorecard is signed. This page
explains why, what serum does about each way an evaluation can be gamed, and where the gaps are.

## The five ways an LLM evaluation gets gamed

| # | Attack | What happens |
|---|---|---|
| T1 | **Contamination** | The test leaks into training data and the model memorizes the answers. |
| T2 | **Overfitting (Goodhart's law)** | A shared public score becomes the target, so people optimize the number instead of the capability. |
| T3 | **Selective reporting** | Someone runs many variants and publishes only the best result. |
| T4 | **Judge bias** | Verbose, confident or well-styled but wrong answers win over an LLM judge. |
| T5 | **Degenerate items** | Probes that every model passes (or fails) stop telling models apart and inflate or flatten scores. |

## What serum does today

| Attack | What serum gives you | How to use it |
|---|---|---|
| T1 | **Private batteries.** A battery you write with `serum init` lives in your repo and is never published, so it is not in anyone's training data. Note that each run sends its probes to the candidate and the judge (instruction, input, reference answer and the candidate's answer go to the judge). | Keep your product's battery in your own repo. Use a local Ollama candidate and judge to keep it on your machine, or providers whose terms exclude training on API data. Run with `--dry-run` to see exactly where each part goes. Treat the six bundled batteries as a quick start: they are public, so a future model may have seen them. |
| T2 | **No shared leaderboard by default.** Scorecards are written only to your terminal, files and CI. Nothing becomes a public target unless you publish it. | Compare models on your battery. Use public numbers only as a starting point. |
| T3 | **Signed, bound scorecards.** `--sign` binds the result to the exact battery (sha256), serum version, judge and run mode (`live`, `replay`, `mock`). `serum verify --battery` checks the battery matches. Mock runs are always labelled and the AgentSkillsPro API refuses to publish them. | Sign the runs you rely on and pin the signer with `serum verify --pubkey`. |
| T4 | **Judge separation and wording anchor.** The judge is chosen separately from the candidate, and serum warns when a model grades its own answers. Literal recall (40% of AQ) checks the reference's key terms independently of the judge, and every judge rationale is kept in the scorecard. | Use a strong judge from a different family (`--judge` or `SERUM_JUDGE`). Read the weakest probes, not just the AQ. |
| T5 | **Per-family breakdown and weakest probes.** Every scorecard shows the mean judge score per probe family and the probes each model did worst on, which exposes items that don't discriminate. | When every model aces a probe, replace it with a harder case from your product. |

For a private battery evaluated on [Amazon Bedrock](../README.md#amazon-bedrock), set both
`--model` and `--judge` explicitly to keep grading on AWS. Check their hosts with
`--dry-run`. An inference profile can route requests beyond the region in the displayed host.
Serum excludes malformed, filtered or truncated Bedrock answers from scoring. Use
`--fail-on-error` to stop the run if any probe fails.

## Known gaps

Be clear-eyed about what a single serum run is today:

- **Single-turn probes graded by an LLM judge.** This is the most gameable combination (T1 + T4).
  Literal recall reduces judge dependence but does not remove it.
- **A signature proves integrity, not honesty.** Whoever holds the key can run many variants and
  sign only the best (T3). Signed scorecards make results tamper-evident and attributable, not
  pre-registered.
- **No item calibration yet.** serum doesn't yet measure probe difficulty or discrimination
  statistically (T5). The per-family view is a manual check.
- **One run is one sample.** Model outputs vary run to run. For decisions that matter, run a battery
  more than once and compare.

## Where this is going

The strongest evaluation is an **objective, multi-step task over a private domain**: the model
(or your agent) must reach an end state that a verifier checks against ground truth. No judge is
needed, and nothing is there to memorize. The concrete steps are in the [roadmap](../ROADMAP.md):
objective verifiers per probe, agentic tasks run through `--cmd`, repeated-run stability, and item
calibration.

## Further reading

- Singh et al., *The Leaderboard Illusion* (2025): how a public leaderboard was gamed through
  selective reporting and data asymmetry. [arXiv:2504.20879](https://arxiv.org/abs/2504.20879)
- White et al., *LiveBench* (2024): contamination-limited evaluation with objective scoring.
  [arXiv:2406.19314](https://arxiv.org/abs/2406.19314)
- Ye et al., *Large Language Model Psychometrics: A Systematic Review* (2025): item response theory and
  calibrated testing for LLMs. [arXiv:2505.08245](https://arxiv.org/abs/2505.08245)
- Zhu et al., *Establishing Best Practices for Building Rigorous Agentic Benchmarks* (2025).
  [arXiv:2507.02825](https://arxiv.org/abs/2507.02825)
