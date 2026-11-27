"""Internal entry point for an isolated Nitro Workbench script process."""

import csv
import os
from pathlib import Path
import site
import sys


job = Path(sys.argv[1])
script_file = sys.argv[2]
if sys.argv[3]:
    site.addsitedir(sys.argv[3])
model_base = sys.argv[4] or None
sys.argv[:] = [script_file]

import numpy as np
import roadrunner_nitro as rn

sys.path.insert(0, os.getcwd())

sbml = (job / "model.xml").read_text(encoding="utf-8")
rr = rn.RoadRunner()
if (job / "input.state").is_file():
    rr.loadState(str(job / "input.state"))
else:
    if "/comp/" in sbml:
        sbml = rn.flatten_comp(sbml, base=model_base)
    rr.load(sbml)


def publish(result, columns=None, time=None):
    """Show a numeric table in the Workbench. Use a time column or pass time=."""
    if columns is None:
        columns = getattr(result, "colnames", None) or None
    values = np.asarray(result, dtype=float)
    if values.ndim == 1:
        values = values.reshape(-1, 1)
    if values.ndim != 2 or not all(values.shape):
        raise ValueError("publish() expects a nonempty numeric table.")
    rows, width = values.shape
    if rows > 100_000 or rows * (width + 1) > 2_000_000 or width > 512:
        raise ValueError("Publish up to 100,000 rows, 512 columns, and 2 million cells.")
    if columns is None:
        columns = [f"Series {i + 1}" for i in range(width)]
    columns = [str(name) for name in columns]
    if len(columns) != width or len(set(columns)) != width or any(
        len(name) > 256 or not name.strip() for name in columns
    ):
        raise ValueError("Provide a unique, nonempty name of up to 256 characters per column.")

    if time is None and "time" in columns:
        x = columns.index("time")
        indices = [x] + [i for i in range(width) if i != x]
        columns = [columns[i] for i in indices]
        rows_to_write = values[:, indices]
    else:
        if time is None:
            axis_name = "Sample index"
            axis = np.arange(rows)
        else:
            axis_name = "time"
            axis = np.asarray(time, dtype=float)
            if axis.shape != (rows,) or not np.isfinite(axis).all():
                raise ValueError("Provide one finite time value per row.")
        if axis_name in columns:
            raise ValueError(f"Column name {axis_name!r} is already in use.")
        columns.insert(0, axis_name)
        rows_to_write = ([x, *row] for x, row in zip(axis, values))

    pending = job / "result.pending"
    with pending.open("w", encoding="utf-8", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(columns)
        writer.writerows(rows_to_write)
    pending.replace(job / "result.csv")


def apply_model(model=None):
    """Apply the script's model state to the Workbench after a successful run."""
    model = namespace["rr"] if model is None else model
    pending = job / "state.pending"
    model.saveState(str(pending))
    pending.replace(job / "output.state")


namespace = {
    "__name__": "__main__",
    "c_api_path": os.environ.get("NITRO_C_API"),
    "__file__": script_file,
    "np": np,
    "rn": rn,
    "rr": rr,
    "sbml": sbml,
    "publish": publish,
    "apply_model": apply_model,
}
source = (job / "script.py").read_text(encoding="utf-8")
exec(compile(source, script_file, "exec"), namespace, namespace)
