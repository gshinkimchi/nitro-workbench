use std::{
    path::Path,
    time::{Duration, Instant},
};

use roadrunner_nitro::rr::{Matrix, RoadRunner, Value};

use crate::engine::{Settings, simulate};

const MAX_TIME: f64 = 1_000_000.0;
const RELATIVE_BAND: f64 = 1e-4;
const ABSOLUTE_BAND: f64 = 1e-7;

#[derive(Default)]
pub struct Details {
    pub notes: Vec<String>,
    pub settling_time: Option<f64>,
}

pub fn run(rr: &mut RoadRunner, settings: &Settings) -> Result<(Matrix, Details), String> {
    if !settings.steady && settings.solver.name == "gillespie" {
        return simulate(rr, settings).map(|matrix| (matrix, Details::default()));
    }
    let snapshot = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    rr.save_state(snapshot.path())?;
    if !settings.steady {
        return match simulate(rr, settings) {
            Ok(matrix) => Ok((matrix, Details::default())),
            Err(reason) if can_retry(&reason) => {
                integrate(rr, snapshot.path(), settings, Some(reason)).map(|(matrix, note)| {
                    (
                        matrix,
                        Details {
                            notes: note.into_iter().collect(),
                            ..Details::default()
                        },
                    )
                })
            }
            Err(reason) => Err(reason),
        };
    }
    settle(rr, snapshot.path(), settings)
}

fn reopen(path: &Path) -> Result<RoadRunner, String> {
    let mut rr = RoadRunner::new();
    rr.load_state(path)?;
    Ok(rr)
}

fn can_retry(error: &str) -> bool {
    error.starts_with("integration failed")
        || error.starts_with("integration went non-finite")
        || error == "rk45: too many steps"
}

fn integrate(
    target: &mut RoadRunner,
    path: &Path,
    settings: &Settings,
    first_error: Option<String>,
) -> Result<(Matrix, Option<String>), String> {
    let steady_solver = target.steady_state_solver().clone();
    let commit = |target: &mut RoadRunner, mut replacement: RoadRunner| {
        *replacement.steady_state_solver_mut() = steady_solver.clone();
        *target = replacement;
    };
    let error = if let Some(first_error) = first_error {
        first_error
    } else {
        let mut first = reopen(path)?;
        match simulate(&mut first, settings) {
            Ok(matrix) => {
                commit(target, first);
                return Ok((matrix, None));
            }
            Err(error) if !can_retry(&error) => return Err(error),
            Err(error) => error,
        }
    };

    let mut fallback = settings.clone();
    let steps = fallback.solver.num("maximum_num_steps");
    if fallback.solver.name == "cvode" && steps < 500_000.0 {
        fallback
            .solver
            .set("maximum_num_steps", Value::Int(500_000))?;
        let mut retry = reopen(path)?;
        if let Ok(matrix) = simulate(&mut retry, &fallback) {
            commit(target, retry);
            return Ok((
                matrix,
                Some("The integrator needed a higher step limit.".into()),
            ));
        }
    }

    let mut left = settings.start;
    let mut right = settings.end;
    let min_span = (right - left) * 1e-3;
    let deadline = Instant::now() + Duration::from_secs(9);
    let mut best = None;
    for _ in 0..14 {
        let middle = left + (right - left) / 2.0;
        if middle <= settings.start || right - left <= min_span || Instant::now() >= deadline {
            break;
        }
        fallback.end = middle;
        let mut attempt = reopen(path)?;
        match simulate(&mut attempt, &fallback) {
            Ok(matrix) => {
                left = middle;
                best = Some((attempt, matrix));
            }
            Err(error) if can_retry(&error) => right = middle,
            Err(error) => return Err(error),
        }
    }
    let (state, matrix) = best.ok_or(error)?;
    commit(target, state);
    Ok((
        matrix,
        Some(format!(
            "Partial result. The integrator reached t = {left:.6} of {}.",
            settings.end
        )),
    ))
}

fn settle(
    target: &mut RoadRunner,
    path: &Path,
    settings: &Settings,
) -> Result<(Matrix, Details), String> {
    if settings.solver.name == "gillespie" {
        return Err("Use a deterministic integrator to trace an approach to steady state.".into());
    }
    if !settings.end.is_finite() || settings.end <= 0.0 {
        return Err("Enter a positive initial horizon.".into());
    }

    let mut fixed = reopen(path)?;
    *fixed.steady_state_solver_mut() = target.steady_state_solver().clone();
    // Solve on the current conserved totals when the loaded model supports reduction.
    let _ = fixed.set_conservation_laws(true);
    let species: Vec<_> = fixed
        .floating_ids()
        .into_iter()
        .map(|id| format!("[{id}]"))
        .collect();
    if species.is_empty() {
        return Err("The model has no floating species to check for settling.".into());
    }
    let residual = fixed
        .steady_state()
        .map_err(|error| format!("Could not find a steady state. {error}"))?;
    if !residual.is_finite() || residual > 1e-4 {
        return Err(format!(
            "The steady-state solver did not converge. Residual {residual:.3e}."
        ));
    }
    let mut equilibrium = fixed.values(&species)?;
    if !equilibrium.iter().all(|value| value.is_finite()) {
        return Err("The steady state contains non-finite concentrations.".into());
    }
    let stability = fixed.full_eigenvalues().ok().and_then(|values| {
        (!values.is_empty()
            && values
                .iter()
                .all(|(re, im)| re.is_finite() && im.is_finite()))
        .then(|| {
            values
                .iter()
                .map(|(re, _)| *re)
                .fold(f64::NEG_INFINITY, f64::max)
        })
    });
    let mut details = Details::default();
    let mut visible = settings.clone();
    visible.start = 0.0;
    visible.end = settings.end.min(MAX_TIME);
    visible.reset = true;
    if let Some(high) = stability.filter(|high| *high > 1e-9) {
        let (matrix, note) = integrate(target, path, &visible, None)?;
        details.notes.push(format!(
            "The steady state is unstable. Largest eigenvalue real part {high:.3e}."
        ));
        details.notes.extend(note);
        return Ok((matrix, details));
    }

    let mut probe = visible.clone();
    probe.selections = species;
    probe.points = 1024.min(10_000_000 / (probe.selections.len() + 1)).max(2);
    let deadline = Instant::now() + Duration::from_secs(12);
    let (mut crossing, mut endpoint_checked, mut probe_note) = (None, None, None);
    loop {
        let mut attempt = reopen(path)?;
        match simulate(&mut attempt, &probe) {
            Ok(matrix) => {
                endpoint_checked = Some(probe.end);
                crossing = stable_tail(&matrix, &equilibrium).map(|row| matrix.get(row, 0));
                // Marginal directions can admit several compatible equilibria. A fresh
                // solve seeded at the end of this trajectory chooses the reachable branch.
                if crossing.is_none() && stability.is_some_and(|high| high.abs() <= 1e-9) {
                    *attempt.steady_state_solver_mut() = fixed.steady_state_solver().clone();
                    let _ = attempt.set_conservation_laws(true);
                    if attempt
                        .steady_state()
                        .is_ok_and(|residual| residual.is_finite() && residual <= 1e-4)
                        && let Ok(candidate) = attempt.values(&probe.selections)
                        && candidate.iter().all(|value| value.is_finite())
                    {
                        crossing = stable_tail(&matrix, &candidate).map(|row| matrix.get(row, 0));
                        if crossing.is_some() {
                            equilibrium = candidate;
                        }
                    }
                }
                if crossing.is_some() || probe.end >= MAX_TIME || Instant::now() >= deadline {
                    break;
                }
                probe.end = (probe.end * 2.0).min(MAX_TIME);
            }
            Err(error) if can_retry(&error) => {
                probe_note = Some(format!(
                    "The settling search stopped before t = {:.6}.",
                    probe.end
                ));
                break;
            }
            Err(error) => return Err(error),
        }
    }
    visible.end = crossing.filter(|t| *t > 0.0).map_or_else(
        || endpoint_checked.unwrap_or(visible.end),
        |t| (1.15 * t).min(MAX_TIME),
    );
    let (matrix, note) = integrate(target, path, &visible, None)?;
    let final_time = matrix
        .data
        .get(matrix.nr.saturating_sub(1) * matrix.nc)
        .copied();
    let final_values = target.values(&probe.selections)?;
    if let Some(time) = crossing.filter(|t| final_time.is_some_and(|end| end >= *t))
        && within_band(final_values.into_iter(), &equilibrium)
    {
        details.settling_time = Some(time);
        details.notes.push(format!(
            "Settled by t = {time:.5}. Steady-state residual {residual:.3e}."
        ));
    } else {
        details.notes.push(format!(
            "The trajectory did not settle within the checked horizon. Steady-state residual {residual:.3e}."
        ));
    }
    if stability.is_none() {
        details
            .notes
            .push("The Jacobian could not verify local stability.".into());
    }
    details.notes.extend(probe_note);
    details.notes.extend(note);
    Ok((matrix, details))
}

fn within_band(values: impl Iterator<Item = f64>, target: &[f64]) -> bool {
    values.zip(target).all(|(value, &goal)| {
        value.is_finite() && (value - goal).abs() <= ABSOLUTE_BAND + RELATIVE_BAND * goal.abs()
    })
}

fn stable_tail(matrix: &Matrix, target: &[f64]) -> Option<usize> {
    if matrix.nr < 2 || matrix.nc != target.len() + 1 {
        return None;
    }
    (0..matrix.nr)
        .rev()
        .take_while(|&row| within_band((1..matrix.nc).map(|col| matrix.get(row, col)), target))
        .last()
        .filter(|&row| row + 1 < matrix.nr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::DEMO;

    fn load(source: &str) -> RoadRunner {
        let parsed = antimony::parse(source);
        assert!(!parsed.has_errors());
        let mut rr = RoadRunner::new();
        rr.load_sbml(&antimony::sbml::write_sbml(&parsed.document), None)
            .unwrap();
        rr
    }

    #[test]
    fn settled_run_uses_a_fixed_point_and_checks_the_final_trajectory() {
        let mut rr = load(DEMO);
        let settings = Settings {
            end: 3.0,
            steady: true,
            selections: rr.selections().to_vec(),
            ..Default::default()
        };
        let (matrix, details) = run(&mut rr, &settings).unwrap();
        assert!(
            details.settling_time.is_some_and(|t| t > 10.0),
            "{:?}",
            details.notes
        );
        assert!(matrix.get(matrix.nr - 1, 0) > settings.end);
        assert!(rr.get_value("[S]").unwrap().abs() <= ABSOLUTE_BAND);
    }

    #[test]
    fn unstable_equilibrium_does_not_expand_the_horizon() {
        let mut rr = load("J0: => S; S; S = 0.1;");
        let settings = Settings {
            end: 2.0,
            steady: true,
            selections: rr.selections().to_vec(),
            ..Default::default()
        };
        let (matrix, details) = run(&mut rr, &settings).unwrap();
        assert_eq!(matrix.get(matrix.nr - 1, 0), 2.0);
        assert!(details.settling_time.is_none());
        assert!(details.notes[0].contains("unstable"));
    }

    #[test]
    fn returns_finite_prefix_for_finite_time_blowup() {
        let mut rr = load("J0: => S; S*S; S = 1;");
        let settings = Settings {
            end: 2.0,
            selections: rr.selections().to_vec(),
            ..Default::default()
        };
        let (matrix, details) = run(&mut rr, &settings).unwrap();
        assert!(
            details
                .notes
                .iter()
                .any(|note| note.contains("Partial result"))
        );
        let reached = matrix.get(matrix.nr - 1, 0);
        assert!((0.94..1.01).contains(&reached), "reached {reached}");
        assert!(matrix.data.iter().all(|value| value.is_finite()));
    }
}
