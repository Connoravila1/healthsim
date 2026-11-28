# llm_agent

LLM decision service for healthsim (DESIGN.md sections 7 and 9). A language
model stands in for an actor (household, insurer or other firm, provider,
employer, entrepreneur) so its choices can be compared with rule-based and
optimizer agents in the same simulated world. It is a third behavioural model,
not assumed to be rational. The Rust side is `crates/hs-llm`.

## Run

```
pip install -e '.[test]'            # anthropic, pydantic (+ pytest)
python -m llm_agent --help
python -m llm_agent --dry-run       # never calls the API; returns each request's fallback
python -m pytest                    # no API calls; the Rust fixtures must exist (cargo test -p hs-llm --test fixtures)
```

Credentials are resolved by the Anthropic SDK (`ANTHROPIC_API_KEY`, or an
`ant auth login` profile). Nothing is stored or prompted for here.

## Model and settings

Default model: `claude-sonnet-5-5`, effort `medium`. Change them, in order of precedence:

1. per request: the optional `"model"` field of an input line;
2. per run: `--model` / `--effort` (hs-llm passes the scenario's `DeciderKind::Llm.model`);
3. `llm_agent/config.toml` (`[service]`), or another file with `--config`.

Any model id works. Use `claude-opus-5-5` or `claude-fable-5-2` for small, careful
samples; `claude-haiku-5-5` is cheapest for very large ones. IDs are exact, with no
date suffixes. For these models the service never sends `thinking`, `budget_tokens`
or `temperature`; depth is `output_config={"effort": ...}`. Structured output uses
`messages.parse(..., output_format=<pydantic model>)`; no forced `tool_choice`.

Refusals: models whose id starts with a prefix in `fallback_prefixes` (Opus, Sonnet,
Fable) are called with `betas=["server-side-fallback-2026-07-01"]` and
`fallbacks="default"`; Haiku 5.5 has no server-side fallback and is called without.
`stop_reason == "refusal"` is checked before any output is read. A refusal (after the
fallback chain also refused) returns the caller's fallback action with `refused: true`.

## Protocol

One JSON object per line. The Rust side may write many lines before reading; each is
a task, at most `--concurrency` calls run at once, answers are written as they finish
(any order). End of input drains and exits. Logs go to stderr.

Input: `{"id": 7, "point": {run_id, actor: {kind, id}, period}, "request": <DecisionRequest>, "fallback": <DecisionResponse>?, "model": "..."?}`

Output: `{"id": 7, "response": <DecisionResponse>|null, "model": "...", "usage": {input_tokens,
output_tokens, cache_creation_input_tokens, cache_read_input_tokens, cost_usd}, "run_cost_usd": 0.0,
"refused": false, "budget_exhausted": false, "fallback": false, "fallback_reason": null, "error": null}`

`fallback: true` means `response` is the supplied fallback (reason `dry_run`, `refused`,
`budget_exhausted` or `error`), or the neutral default if none was supplied.

`<DecisionRequest>` and `<DecisionResponse>` are exactly the serde JSON of `hs_core::decide`.
Money is whole cents. One exception: `Action::Found(Option<..>)` cannot round-trip through
serde, so it is sent as `{"type":"found","enterprise": null | {NewEnterprise}}` and rebuilt by hs-llm.

## Errors, cost

* 429: the SDK retries first; a 429 that still arrives is retried up to three more times,
  waiting `retry-after` (a 429 without it, the spend cap, is not retried).
* 400 and other 4xx/5xx after the SDK's retries: an error response with the fallback.
  A 401 stops further calls for the run.
* Cost: usage is summed per run and priced from `[prices]` in `config.toml` (approximate;
  unknown models use the high `default` row). `--max-cost-usd N` refuses to start a call once
  spent plus an estimate for calls in flight reaches N, and returns the fallback with
  `budget_exhausted: true`. Calls already in flight can overshoot slightly.

## Prompts

`prompts.py`: one stable system prompt per actor kind (sent first, with `cache_control`, so
repeated calls read it from the prompt cache), neutral: it describes the role and what
usually matters to it, never names a policy regime or label, never says what is right. The
user message is the decision plus the request facts as compact JSON. `outputs.py` holds the
small output schema per request type and builds the Rust `Action` JSON from it, checking
that ids exist and avenues are available.

## Schema consistency

`tests/fixtures/requests/*.json` are written by the Rust tests from the real types;
`tests/test_schema.py` loads them into the pydantic models in `models.py` (unknown fields are
rejected). `tests/fixtures/actions/*.json` are written by the Python tests and checked by Rust.
