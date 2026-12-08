use segra_native::{ObsRuntimeService, ObsRuntimeStatus};
use std::time::{Duration, Instant};

fn main() -> Result<(), String> {
    let service = ObsRuntimeService::default();
    service.initialize();
    let deadline = Instant::now() + Duration::from_secs(45);

    loop {
        match service.status() {
            ObsRuntimeStatus::Initialized { version } => {
                println!("OBS runtime bootstrap passed for OBS {version}.");
                return Ok(());
            }
            ObsRuntimeStatus::CanvasReady { .. } => {
                return Err(
                    "OBS bootstrap smoke unexpectedly configured the capture canvas".to_owned(),
                );
            }
            ObsRuntimeStatus::StartingRecording { .. }
            | ObsRuntimeStatus::Recording { .. }
            | ObsRuntimeStatus::RecordingStopFailed { .. }
            | ObsRuntimeStatus::StoppingRecording { .. }
            | ObsRuntimeStatus::SessionSaved { .. }
            | ObsRuntimeStatus::StartingReplayBuffer { .. }
            | ObsRuntimeStatus::ReplayBuffering { .. }
            | ObsRuntimeStatus::SavingReplayBuffer { .. }
            | ObsRuntimeStatus::ReplayBufferSaved { .. }
            | ObsRuntimeStatus::ReplayBufferSaveFailed { .. }
            | ObsRuntimeStatus::StoppingReplayBuffer { .. }
            | ObsRuntimeStatus::ReplayBufferStopFailed { .. }
            | ObsRuntimeStatus::ReplayBufferStopped { .. } => {
                return Err("OBS bootstrap smoke unexpectedly started a capture output".to_owned());
            }
            ObsRuntimeStatus::Failed(error) => return Err(error),
            ObsRuntimeStatus::Stopped => return Err("OBS runtime worker stopped early".to_owned()),
            ObsRuntimeStatus::NotStarted | ObsRuntimeStatus::Starting => {
                if Instant::now() >= deadline {
                    return Err("OBS runtime startup timed out after 45 seconds".to_owned());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}
