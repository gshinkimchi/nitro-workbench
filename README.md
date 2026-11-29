# Nitro Workbench

A native SBML and Antimony workbench built with egui, egui-elegance, and [RoadRunner Nitro](https://github.com/gshinkimchi/libroadrunner_nitro).

## Open the app

Open **Nitro Workbench.app** inside `dist`, or extract `Nitro-Workbench-macOS-arm64.zip` and open the app. The packaged build for Apple Silicon macOS includes the engine, Python, NumPy, Matplotlib, and the Nitro Python and C APIs. The app opens to your local project library. Open the bundled branching pathway from that screen to see a completed simulation.

The local package is ad hoc signed. A browser-downloaded copy may require approval in macOS Privacy & Security because the build is not notarized.

## Manage projects

- **New project** opens an empty workspace for a pasted or imported model. **Import model** creates a project from an SBML, Antimony, or Nitro state file.
- Use **Save project** or **Cmd/Ctrl+S** to save the loaded model, model-source draft, current engine state, Python script, and simulation setup. Nitro also saves when you return to Projects or close an open project window.
- The library stores projects under `~/Library/Application Support/Nitro Workbench/Projects` on macOS. Export time-course and analysis results as CSV to keep those tables.

## Bring over an SB-modeling-agent workspace

From **Projects → Import → SB-modeling-agent workspace**, choose the repository, its `workspace` folder, or a single project folder. Nitro copies the model, run setup, conversations, and project files into its own library. Open **Files** to view imported artifacts and **Assistant** to read conversations. **Find** or **Cmd/Ctrl+F** searches the open project.

## Work with a model

1. Choose **Import model** or drop an SBML, Antimony, or `.nitrostate` file onto the window. To paste or edit a model, use **Model source**.
2. In **Workspace**, select a species or reaction on the network. Select a chart legend entry to highlight the corresponding species or reaction in the diagram. **Expand network** gives the diagram the full working area.
3. Set the simulation interval, output points, integrator, and symbols in **Run setup**. **Advanced settings** includes solver settings and conserved moieties. Use **Symbols** to inspect or edit the model's values. To edit a species' starting concentration, select **Use as initial value**.
4. Choose **Run simulation** or press **Cmd/Ctrl+Enter**. Use **Data** to inspect the time course. **Export** saves CSV, SVG, or a 2× PNG. Choose **Steady state** to plot the approach to a fixed point, with a marker when the trajectory settles. The chart reports a partial trajectory when the integrator reaches only part of the requested interval. The **Model** menu exports SBML or saves the Nitro state.
5. Open **Analysis** for steady state, structure matrices, Jacobians, eigenvalues, frequency response, elasticity, metabolic control, and parameter scans. Export any result as CSV or use **Model → Export run report** for a Markdown summary.

Nitro uses [PathwayDesigner-rs](https://github.com/sys-bio/PathwayDesigner-rs) to read complete SBML layouts and arrange ordinary models. Imported layouts retain primary node positions, compartment frames, and available reactant and product routes. Large or unsupported automatic layouts can fall back to Nitro's own layout. The projects screen takes its searchable, document-first structure from [SB-modeling-agent](https://github.com/gshinkimchi/SB-modeling-agent).

## Assistant

Choose **Assistant → Connection settings**. Point the app at an OpenAI-compatible endpoint and choose a model ID. A local Ollama endpoint typically uses `http://127.0.0.1:11434/v1`. Remote servers use HTTPS. The API key stays in memory for the current app session. Model source and the last-run summary are shared with the chosen endpoint only when you select the context checkbox.

The assistant streams responses into the project conversation. A complete Antimony or SBML code block can be reviewed in Model source and loaded from there. See [SB-modeling-agent parity](SB-MODELING-PARITY.md) for the remaining migration work.

## Run Python

Open **Python** to edit, load, save, and run a script. The console streams output and **Stop** interrupts the script. Scripts run as local Python processes. A script with a file path runs in its own directory. An untitled script runs in the model's directory, or in your home folder for the bundled example. Use scripts you trust.

`rr` is a RoadRunner copy initialized from the current model state. Its solver settings start at Nitro's defaults. Call `rr.reset()` to start from the model's initial conditions. Use `publish(result)` to send a time course to Workspace and `apply_model()` to replace the workspace model after a successful run.

```python
rr.reset()
result = rr.simulate(0, 24, 121)
print(result[-1])
publish(result)
```

The full upstream Python package is importable as `roadrunner_nitro`, with `rn` and `np` already available as shortcuts. Use the package directly for features outside the point-and-click controls. `c_api_path` points to the bundled C dynamic library for scripts that use `ctypes`. The C headers are in the app's `Contents/Resources/nitro-runtime/include`. Matplotlib uses a noninteractive backend, so use `savefig()` to write figures.

## Build from source

On macOS, install Rust 1.97 or newer, Git, Xcode Command Line Tools, and [uv](https://docs.astral.sh/uv/getting-started/installation/). Run the following from this folder.

```sh
scripts/package-macos.sh
```

The script builds the app and ZIP in `dist`. For a development run with scripting enabled, use `scripts/prepare-runtime.sh` followed by `cargo run --locked`. Run `cargo test --locked` for the standard tests and `NITRO_WORKBENCH_RUNTIME="$PWD/target/nitro-runtime" cargo test --locked python_publishes -- --ignored` to exercise the installed Python runtime. Apple Silicon macOS is the verified distribution target.
