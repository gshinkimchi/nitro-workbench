use std::fmt::Write;

use crate::{
    analysis_view::AnalysisResult,
    engine::{Model, Run, Settings},
};

pub fn markdown(
    model: &Model,
    settings: &Settings,
    course: Option<&Run>,
    analysis: Option<&AnalysisResult>,
) -> String {
    let one_line = |text: &str| text.replace(['\r', '\n'], " ");
    let mut report = format!("# {}\n\n", one_line(&model.name));
    let _ = writeln!(
        report,
        "RoadRunner Nitro · {} · {} species · {} reactions\n",
        model.source_kind,
        model.network.species.len(),
        model.network.reactions.len()
    );
    if let Some(run) = course {
        let matrix = &run.matrix;
        let _ = writeln!(
            report,
            "## {}\n\nIntegrator or source: `{}`\n\nOutput rows: {}\n",
            one_line(&run.label),
            one_line(&run.solver),
            matrix.nr
        );
        for note in &run.details.notes {
            let _ = writeln!(report, "- {note}");
        }
        if matrix.nr > 0 {
            report.push_str("\n### Final output row\n\n| Selection | Value |\n|---|---:|\n");
            for (column, name) in matrix.cols.iter().take(matrix.nc).enumerate() {
                let _ = writeln!(
                    report,
                    "| {} | {:.8e} |",
                    cell(name),
                    matrix.get(matrix.nr - 1, column)
                );
            }
        }
        report.push('\n');
    } else {
        let _ = writeln!(
            report,
            "## Run setup\n\nIntegrator: `{}`\n\nStart: {} · End: {} · Output points: {}\n",
            settings.solver.name, settings.start, settings.end, settings.points
        );
    }

    if let Some(analysis) = analysis {
        let _ = writeln!(report, "## {}\n", one_line(&analysis.title));
        if let Some(note) = &analysis.note {
            let _ = writeln!(report, "{note}\n");
        }
        let matrix = &analysis.matrix;
        let col_limit = matrix.nc.min(20);
        let row_limit = matrix.nr.min(200);
        if col_limit != 0 && row_limit != 0 {
            let row_labelled = matrix.rows.len() == matrix.nr;
            let mut header = if row_labelled {
                vec!["ID".into()]
            } else {
                Vec::new()
            };
            header.extend(matrix.cols.iter().take(col_limit).map(|name| cell(name)));
            let _ = writeln!(
                report,
                "| {} |\n| {} |",
                header.join(" | "),
                vec!["---"; header.len()].join(" | ")
            );
            for row in 0..row_limit {
                let mut values = if row_labelled {
                    vec![cell(&matrix.rows[row])]
                } else {
                    Vec::new()
                };
                values.extend((0..col_limit).map(|col| format!("{:.5e}", matrix.get(row, col))));
                let _ = writeln!(report, "| {} |", values.join(" | "));
            }
            if col_limit < matrix.nc || row_limit < matrix.nr {
                report.push_str("\nPreview only. Export the analysis as CSV for the full table.\n");
            }
        }
        report.push('\n');
    }
    let delimiter = {
        let mut value = "```".to_owned();
        while model.source.contains(&value) {
            value.push('`');
        }
        value
    };
    let lang = if model.source_kind == "SBML" {
        "xml"
    } else {
        "antimony"
    };
    let _ = writeln!(
        report,
        "## Model source\n\n{delimiter}{lang}\n{}\n{delimiter}",
        model.source.trim_end()
    );
    report
}

fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}
