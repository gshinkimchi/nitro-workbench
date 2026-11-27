use roadrunner_nitro::rr::{Matrix, RoadRunner};

#[derive(Debug)]
pub struct Scan {
    pub parameter: String,
    pub observable: String,
    pub low: f64,
    pub high: f64,
    pub points: usize,
}

pub fn run(rr: &RoadRunner, scan: &Scan) -> Result<(Matrix, String), String> {
    if !scan.low.is_finite() || !scan.high.is_finite() || scan.low <= 0.0 || scan.high <= scan.low {
        return Err("Choose positive factors with the upper factor above the lower one.".into());
    }
    if !(2..=101).contains(&scan.points) {
        return Err("Choose between 2 and 101 scan points.".into());
    }
    let snapshot = tempfile::NamedTempFile::new().map_err(|error| error.to_string())?;
    rr.save_state(snapshot.path())?;
    let mut attempt = RoadRunner::new();
    attempt.load_state(snapshot.path())?;
    *attempt.steady_state_solver_mut() = rr.steady_state_solver().clone();
    let baseline = attempt.get_value(&scan.parameter)?;
    if !baseline.is_finite() || baseline == 0.0 {
        return Err(format!(
            "{} needs a nonzero baseline to run a multiplicative scan.",
            scan.parameter
        ));
    }
    let log_low = scan.low.ln();
    let log_high = scan.high.ln();
    let mut sample = Vec::with_capacity(scan.points * 3);
    let mut note = format!(
        "{} baseline {baseline:.6}. Each point starts with the same initial conditions.",
        scan.parameter
    );
    for i in 0..scan.points {
        let t = i as f64 / (scan.points - 1) as f64;
        let factor = (log_low + t * (log_high - log_low)).exp();
        let requested = factor * baseline;
        let solve = |attempt: &mut RoadRunner| -> Result<f64, String> {
            if !requested.is_finite() {
                return Err("The requested value is outside the numeric range.".into());
            }
            let prepare = |attempt: &mut RoadRunner| -> Result<(), String> {
                attempt.load_state(snapshot.path())?;
                attempt.reset()?;
                attempt.set_value(&scan.parameter, requested)?;
                let _ = attempt.set_conservation_laws(true);
                Ok(())
            };
            prepare(attempt)?;
            let mut residual = attempt.steady_state();
            let marginal = residual.is_ok()
                && attempt.full_eigenvalues().is_ok_and(|values| {
                    values.iter().any(|(real, imag)| real.hypot(*imag) <= 1e-9)
                });
            if marginal
                || !residual
                    .as_ref()
                    .is_ok_and(|residual| residual.is_finite() && *residual <= 1e-4)
            {
                // A bounded integration gives the fixed-point solver a better starting
                // state. The numerical result still has to pass the residual check.
                prepare(attempt)?;
                attempt.start = attempt.time().max(0.0);
                attempt.end = attempt.start + 240.0;
                attempt.points = 2;
                attempt.set_selections(&["time".into()])?;
                attempt.simulate()?;
                let rates = attempt.rates_of_change()?;
                let residual_at_end = rates.iter().map(|rate| rate.abs()).fold(0.0, f64::max);
                residual = if !rates.is_empty()
                    && rates.iter().all(|rate| rate.is_finite())
                    && residual_at_end <= 1e-8
                {
                    Ok(residual_at_end)
                } else {
                    attempt.steady_state()
                };
            }
            let residual = residual?;
            if !residual.is_finite() || residual > 1e-4 {
                return Err(format!("The steady-state residual was {residual:.3e}."));
            }
            let value = attempt.get_value(&scan.parameter)?;
            if (value - requested).abs() > 1e-9 * requested.abs().max(1.0) {
                return Err("The model changed the scanned parameter during the solve.".into());
            }
            let observable = attempt.get_value(&scan.observable)?;
            if !observable.is_finite() {
                return Err("The observable was not finite.".into());
            }
            Ok(observable)
        };
        match solve(&mut attempt) {
            Ok(observable) => sample.extend([factor, requested, observable]),
            Err(error) if sample.is_empty() => {
                return Err(format!("Scan stopped at {factor:.4}×. {error}"));
            }
            Err(error) => {
                note.push_str(&format!(" Scan stopped at {factor:.4}×. {error}"));
                break;
            }
        }
    }
    Ok((
        Matrix {
            nr: sample.len() / 3,
            nc: 3,
            rows: Vec::new(),
            cols: vec![
                "Baseline multiplier".into(),
                scan.parameter.clone(),
                scan.observable.clone(),
            ],
            data: sample,
        },
        note,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn marginal_branch_scan_keeps_the_physically_reachable_product() {
        let mut rr = RoadRunner::new();
        let demo = antimony::parse(crate::engine::DEMO);
        rr.load_sbml(&antimony::sbml::write_sbml(&demo.document), None)
            .unwrap();
        let scan = Scan {
            parameter: "k_convert".into(),
            observable: "[P]".into(),
            low: 0.25,
            high: 4.0,
            points: 9,
        };
        let (result, note) = run(&rr, &scan).unwrap();
        assert_eq!(result.nr, 9, "{note}");
        let expected = 10.0 * 0.19 / 0.29;
        for row in 0..result.nr {
            assert!(
                (result.get(row, 2) - expected).abs() < 1e-5,
                "{}",
                result.get(row, 2)
            );
        }
    }

    #[test]
    fn parameter_scan_reads_each_observable_without_editing_the_project() {
        let mut rr = RoadRunner::new();
        let model = antimony::parse("J0: => S; source; J1: S => ; k*S; S = 0; k = 1; source = 2;");
        rr.load_sbml(&antimony::sbml::write_sbml(&model.document), None)
            .unwrap();
        let scan = Scan {
            parameter: "k".into(),
            observable: "[S]".into(),
            low: 0.5,
            high: 2.0,
            points: 3,
        };
        let (result, _) = run(&rr, &scan).unwrap();
        for (row, expected) in [4.0, 2.0, 1.0].into_iter().enumerate() {
            assert!((result.get(row, 2) - expected).abs() < 1e-6);
        }
        assert_eq!(rr.get_value("k").unwrap(), 1.0);
    }
}
