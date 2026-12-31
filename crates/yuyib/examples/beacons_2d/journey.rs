//! Cross-check one queued trip against the three separate visits in `--check`.

use super::{
    Command, Duration, Game, RenderViewport, Result, UiImages,
    model::STEP,
    terrain::{self, LIGHTS},
};

const STEPS: usize = 58;

fn reach(game: &mut Game, index: usize) -> Result<()> {
    // Bound the replay independently of the queue, even if motion stalls.
    for _ in game.steps..STEPS {
        game.tick(STEP)?;
        if game.route.cell() == LIGHTS[index] {
            let remaining = LIGHTS[index + 1..].iter().copied();
            if !game.status.lit[index] || !game.route.waypoints().eq(remaining) {
                return Err(format!("Incorrect itinerary after beacon {}", index + 1).into());
            }
            return Ok(());
        }
    }
    Err(format!("Itinerary missed beacon {} within {STEPS} steps", index + 1).into())
}

fn replay(view: RenderViewport) -> Result<Game> {
    let mut trip = Game::new(view, UiImages::default())?;
    trip.command(Command::Visit(0));
    for i in [1, 2] {
        trip.command(Command::Append);
        trip.command(Command::Visit(i));
    }
    if !trip.route.waypoints().eq(LIGHTS) {
        return Err("Could not queue all three beacons in order".into());
    }
    trip.tick(Duration::ZERO)?;
    reach(&mut trip, 0)?;
    let half = STEP / 2;
    trip.tick(half)?;
    if trip.route.segment_elapsed() != half {
        return Err("Itinerary did not advance half a step past the first beacon".into());
    }
    let saved = trip.checkpoint()?;
    if !saved.starts_with(b"YBCN\x02\x00") {
        return Err("Two remaining beacons require a YBCN v2 checkpoint".into());
    }

    let mut resumed = Game::new(view, UiImages::default())?;
    resumed.restore(&saved)?;
    resumed.tick(Duration::ZERO)?;
    // Both endpoints and the exact elapsed duration define the position.
    if resumed.route.cell() != trip.route.cell() || resumed.route.segment_elapsed() != half {
        return Err("YBCN v2 lost the partial step".into());
    }
    if !resumed.route.remaining().eq(trip.route.remaining())
        || !resumed.route.waypoints().eq(trip.route.waypoints())
    {
        return Err("YBCN v2 changed the route or waypoint order".into());
    }
    reach(&mut resumed, 1)?;
    if !resumed.checkpoint()?.starts_with(b"YBCN\x01\x00") {
        return Err("The last leg did not return to YBCN v1".into());
    }
    reach(&mut resumed, 2)?;
    Ok(resumed)
}

pub(super) fn check(reference: &Game) -> Result<()> {
    let trip = replay(reference.view)?;
    if trip.steps != STEPS || reference.steps != STEPS {
        return Err(format!(
            "Expected {STEPS} steps, got {} queued and {} separate",
            trip.steps, reference.steps
        )
        .into());
    }
    if trip.time != reference.time {
        return Err(format!(
            "Itinerary took {:?}, expected {:?}",
            trip.time, reference.time
        )
        .into());
    }
    if trip.route.cell() != reference.route.cell()
        || trip.route.destination().is_some()
        || reference.route.destination().is_some()
    {
        return Err("Itinerary did not stop at the reference position".into());
    }
    if !trip.status.won() || trip.status.lit != reference.status.lit {
        return Err("Itinerary and reference disagree on lit beacons".into());
    }
    if trip.daylight.value() != reference.daylight.value() {
        return Err("Itinerary and reference ended at different times of day".into());
    }
    if trip.fog.stats().explored != reference.fog.stats().explored {
        return Err("Itinerary and reference explored different numbers of cells".into());
    }
    if let Some(cell) =
        terrain::cells().find(|&p| trip.fog.is_explored(p) != reference.fog.is_explored(p))
    {
        return Err(format!("Itinerary and reference disagree on exploration at {cell:?}").into());
    }
    Ok(())
}

#[test]
fn rejects_a_reference_with_extra_travel_time() -> Result<()> {
    let mut reference = replay(super::hud::viewport(super::hud::SIZE))?;
    reference.time += STEP;
    assert!(check(&reference).is_err());
    Ok(())
}
