# Docs index

Status of the project: [`CHECKLIST.md`](CHECKLIST.md) and [`challenge-coverage.md`](challenge-coverage.md). Back to the [root README](../README.md).

## Start here
- [`challenge-coverage.md`](challenge-coverage.md): every requirement of Challenge 01 and its honest status
- [`CHECKLIST.md`](CHECKLIST.md): what is built, in progress, and missing
- [`how-the-simulation-works.md`](how-the-simulation-works.md): one page on the simulator, with sources
- [`demo-hosting.md`](demo-hosting.md): hosting a live demo through a tunnel
- [`CODEBUDDY.md`](CODEBUDDY.md): how CodeBuddy / HY4 are used, with measurements

## Design and decisions
- [`decisions.md`](decisions.md): decision log (status banner for the 9 Dec changes)
- [`ai-data-design.md`](ai-data-design.md): data model, heatmap layers, HY4 tools (design; database not built)
- [`scenario-lab.md`](scenario-lab.md): simulated floor controls, events, presets
- [`architecture.html`](architecture.html): architecture diagram
- [`../PLAN.md`](../PLAN.md): original build plan; [`../AGENTS.md`](../AGENTS.md): instructions for coding agents
- [`../design/DESIGN-BRIEF.md`](../design/DESIGN-BRIEF.md): look and feel; mockups in [`../design/ui/`](../design/ui/README.md)

## Research
- [`industry-research.md`](industry-research.md): LOS standards, simulator model, evaluation metrics
- [`stack-research.md`](stack-research.md): decided stack and versions
- [`sensor-strategy.md`](sensor-strategy.md): sensors beyond cameras (post-submission ideas)
- [`vision.md`](vision.md): real footage, count accuracy and the video-to-records pipeline

## Specs
- [`specs/eval-baseline-w0.txt`](specs/eval-baseline-w0.txt): seeded evaluation table (read by code and CI; do not move)

## Results
- [`results/`](results/): count accuracy (`count-accuracy.*`), staffing plans (`staffing-*.json`), pipeline demo and clip measurements

## Pitch material
- [`pitch-deck.html`](pitch-deck.html): the deck
- [`5g-architecture-slide.html`](5g-architecture-slide.html): how data flows over 5G
- [`ai-vs-traditional.html`](ai-vs-traditional.html): AI vs a traditional approach
- [`cost-comparison.html`](cost-comparison.html): cost comparison (backup slide, not in the product)
- [`pitch-assets/`](pitch-assets/): app screenshots for the deck and README
- `flowline-explainer-video/`, `flowline-why-video/`: video projects (large, git-ignored)

## Archive
Finished or superseded; kept for history. See [`archive/`](archive/).
- [`archive/w1-features.md`](archive/w1-features.md): wave 1 feature spec
- [`archive/controls-and-floor-editor.md`](archive/controls-and-floor-editor.md): controls and floor editor spec
- [`archive/video-floorplan.md`](archive/video-floorplan.md): video to floor plan spec (built)
- [`archive/policy_sim.py`](archive/policy_sim.py), [`archive/policy-sim-results.json`](archive/policy-sim-results.json): early Python toy model, superseded by the Rust `sim` evaluation
