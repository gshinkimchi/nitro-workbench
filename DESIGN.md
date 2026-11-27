---
name: Nitro Workbench
description: A native workbench for tracing a reaction network through its simulated time course.
colors:
  action-ink: "#263444"
  action-ink-hover: "#384a5b"
  signal-teal: "#0d7068"
  busy-amber: "#8f5b18"
  error-red: "#a42839"
  workbench: "#ffffff"
  rail: "#f7f9fc"
  field: "#f2f5f9"
  canvas: "#fafcfe"
  rule: "#d1dae5"
  plot-grid: "#c3d0dd"
  ink: "#1e2837"
  muted-ink: "#536275"
  faint-ink: "#5c6b7e"
  canvas-ink: "#253039"
  canvas-muted: "#536275"
  network-edge: "#516370"
  reaction-mark: "#516370"
  run-label: "#ffffff"
  species-aqua: "#127167"
  species-apricot: "#9b5119"
  species-cornflower: "#2b56ac"
  species-rose: "#a03763"
  species-lime: "#506b1d"
  species-lilac: "#67449e"
  species-coral: "#a43d30"
  species-ice: "#21688c"
  species-gold: "#846218"
  species-mint: "#2d7044"
typography:
  display:
    fontFamily: "Figtree, Ubuntu, sans-serif"
    fontSize: "30px"
    fontWeight: 400
  headline:
    fontFamily: "Figtree, Ubuntu, sans-serif"
    fontSize: "19px"
    fontWeight: 400
  title:
    fontFamily: "Figtree, Ubuntu, sans-serif"
    fontSize: "17px"
    fontWeight: 400
  body:
    fontFamily: "Figtree, Ubuntu, sans-serif"
    fontSize: "14px"
    fontWeight: 400
  control:
    fontFamily: "Figtree, Ubuntu, sans-serif"
    fontSize: "13.5px"
    fontWeight: 400
  label:
    fontFamily: "Figtree, Ubuntu, sans-serif"
    fontSize: "12px"
    fontWeight: 400
  data:
    fontFamily: "Hack, Ubuntu, monospace"
    fontSize: "13px"
  tick:
    fontFamily: "Hack, Ubuntu, monospace"
    fontSize: "11px"
rounded:
  square: "0px"
  canvas: "3px"
  matrix: "5px"
  control: "6px"
  menu: "8px"
  window: "10px"
spacing:
  item-inline: "8px"
  item-block: "5px"
  section: "12px"
  rail-inline: "14px"
  code-inset: "8px"
  cell-inset: "10px"
components:
  button-primary:
    backgroundColor: "{colors.action-ink}"
    textColor: "{colors.run-label}"
    typography: "{typography.control}"
    rounded: "{rounded.control}"
    padding: "6.5px 14px"
  button-primary-hover:
    backgroundColor: "{colors.action-ink-hover}"
  button-outline:
    textColor: "{colors.muted-ink}"
    typography: "{typography.label}"
    rounded: "{rounded.control}"
    padding: "3.9px 8.4px"
  select-field:
    backgroundColor: "{colors.field}"
    textColor: "{colors.ink}"
    typography: "{typography.body}"
    rounded: "{rounded.control}"
  tab:
    textColor: "{colors.faint-ink}"
    typography: "{typography.control}"
    rounded: "{rounded.square}"
    padding: "10px 14px"
  tab-selected:
    textColor: "{colors.signal-teal}"
  inspector:
    backgroundColor: "{colors.rail}"
    rounded: "{rounded.square}"
    padding: "12px 14px"
  trace-key:
    backgroundColor: "{colors.field}"
    rounded: "{rounded.control}"
  reaction-canvas:
    backgroundColor: "{colors.canvas}"
    textColor: "{colors.canvas-ink}"
    rounded: "{rounded.canvas}"
  matrix:
    backgroundColor: "{colors.field}"
    textColor: "{colors.ink}"
    typography: "{typography.data}"
    rounded: "{rounded.matrix}"
  code-editor:
    backgroundColor: "{colors.field}"
    textColor: "{colors.ink}"
    rounded: "{rounded.square}"
    padding: "{spacing.code-inset}"
---

# Design System for Nitro Workbench

## Overview

**Creative North Star: "The Reaction Plate"**

A searchable Projects screen is the entry point. The reaction network and its time course use related light analytical surfaces. The same species can be followed from a graph node to a chart trace and an identifier in the inspector. Grids, labels, and visible values make it possible to read each view on its own.

The workbench stays dense and quiet while the user runs a model, changes settings, or reads results. Pale blue-gray rails contain controls, the current project stays visible across views, and teal marks navigation and focus.

**Key Characteristics:**

- White working surfaces with pale blue-gray rails and hairlines
- Stable categorical colors paired with species identifiers
- Proportional UI text and monospaced data
- Flat rails and compact controls beside the work they affect

## Colors

Slate ink supports readable controls on a white surface. A pale analytical canvas joins the pathway and chart.

### Primary

- **Action Ink** fills actions that execute the current operation. The hover tint lightens the same fill, and the label stays white.
- **Signal Teal** marks active tabs, keyboard focus on action buttons, and ready status. Error Red and Busy Amber are paired with text in the status area.

### Secondary

- **Species colors** are categorical. The palette cycles through ten readable hues in model order. PathwayDesigner can supply a hue from an authored SBML color. Chart outputs without a matching species can also draw from this palette.

### Neutral

- **Workbench, Rail, and Field** establish the app background, control-panel bands, and recessed controls or code regions. The Rule color separates adjacent regions and outlines controls.
- **Canvas and Plot Grid** give the diagram and plot a shared light ground. Only the plot uses a coordinate grid.
- **Ink, Muted Ink, and Faint Ink** set the hierarchy for content, supporting text, and inactive tabs. Canvas Ink and Canvas Muted serve the drawing surfaces. Network Edge and Reaction Mark identify connectors and small process squares.

**The Species Identity Rule.** Use the same species color and a readable identifier wherever a species appears as a node, trace, legend entry, or selected symbol.

## Typography

The native UI uses bundled Figtree for proportional text and Hack for monospace, with Ubuntu Light as a mono fallback for missing glyphs. Sizes below are egui logical points, represented as CSS pixels in the token file for previews. Size and ink establish the hierarchy, with egui’s strong text treatment changing ink color.

- **Display (30 pt)** presents the current model and **Projects (34 pt)** heads the library.
- **Headline (19 pt)** names analysis results. **Title (17 pt)** labels workbench sections.
- **Body (14 pt)** sets controls’ adjacent labels and explanatory text. Elegance button and tab labels use 13.5 pt, with built-in egui button text set to 13 pt.
- **Label (12 pt)** sets metadata, status, and compact outline actions.
- **Data (13 pt)** sets matrix cells in monospace. Legend and inspector identifiers also use monospace. **Tick (11 pt)** sets chart tick values in monospace.

## Layout

Use a searchable file list and a sample model preview on the Projects screen. Keep model identity above workbench navigation. Pair the analytical canvases in the flexible main area and place the controls they affect in an adjacent, vertically scrolling rail. Analysis wraps configuration controls above its result. Python and Model source give the editors the available content width.

The normal window opens at 1280 × 840 logical points and supports a minimum of 760 × 660. When available workspace width falls below 820 points, the inspector narrows from 278 to 222 points and the network takes a smaller share of available height. Main content has 21-point horizontal and 14-point vertical insets. Default item spacing is 8 points horizontally and 5 vertically. Use the 12-point section step to separate groups inside the rail.

## Elevation & Depth

The workbench, rail, and analytical surfaces sit flat. Recessed fields and editors use darker fills and fine rules. Native egui windows and popups retain their light-theme shadows for overlays.

**The Flat Surface Rule.** Use changes in fill and one-point rules to separate permanent regions. Reserve shadow depth for floating windows and menus.

## Shapes

Square edges define rails and editor frames. Canvases (3 pt) and matrix frames (5 pt) have slight rounding, and compact controls share softened corners (6 pt). Within the network, floating species have rounded rectangles with a scale-dependent radius, boundary species have square corners, and reactions use small squares. Directional edges carry arrows, and modifiers use dashed connectors.

## Components

### Actions

The main operation uses a filled slate button. Secondary actions use a small transparent outline button with muted text, a one-point rule, and a faint wash on hover. The shared Elegance button uses a two-point inset focus stroke for keyboard navigation. Disabled buttons dim; an analysis in progress can show animated stripes and suppress repeat activation.

### Fields and editors

Numeric values and selectors sit in recessed fields with stroked, rounded edges. Built-in controls use a lighter stroke on hover and the focus accent for active or open states. The code editor and console have pale inset surfaces and one-point outlines. Source text and console output are monospaced, with horizontal and vertical scrolling.

### Navigation and trace keys

Tabs are compact text above a baseline. The active tab uses teal text and an inset two-point underline. Inactive tab text gains contrast on hover. Trace keys carry the category-colored identifier in monospace. A selected key repeats the species color on its border.

### Reaction network and time course

PathwayDesigner arranges ordinary SBML models and preserves available geometry from authored layouts. Species nodes use pastel fills with a stronger species-colored outline. Species selection thickens the node and adjacent edges and emphasizes the corresponding trace and identifier. Selected traces move to the top of the drawing order and increase from 1.65 to 3 points, while other traces recede. Graph panning, zooming, and fitting stay available near the diagram, while the plot offers a crosshair, a value readout near a sample, and independent axis reset.

### Result matrices

Read values in stable 126-point columns and 30-point rows. Alternate the field and rail fills in the body. The header stays visible while rows scroll, and a one-point rule separates it from the data. Keep row identifiers left-aligned, numeric cells right-aligned, and values selectable.

## Do's and Don'ts

- **Do** keep the current model visible while switching views.
- **Do** pair selection color with a readable identifier and a visible stroke, shape, or line-weight change.
- **Do** separate data and controls with tonal surfaces and fine rules.
- **Don't** reassign a species color between the graph, chart, and inspector.
- **Don't** use the categorical palette to decorate general controls.
- **Don't** fill the tab background to indicate selection in the main, analysis, or inspector tab bars.
