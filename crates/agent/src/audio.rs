//! Live audio of the Frame (what plays on the default sink, i.e. the headset speakers),
//! shared by all listeners. Recorded from the sink's monitor over PipeWire's PulseAudio
//! socket (pure-Rust client, no libpulse) as raw s16le PCM: ~1.5 Mbit/s for 48 kHz stereo,
//! fine on the LAN and no codec to bundle.
//!
//! Like the video stream it runs only while someone listens: the first listener creates the
//! record stream, it's deleted shortly after the last one leaves.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use axum::body::Bytes;
use pulseaudio::protocol::stream::{BufferAttr, StreamFlags};
use pulseaudio::protocol::{self, RecordStreamParams, SampleFormat, SampleSpec};
use pulseaudio::{Client, ClientError};
use serde::Serialize;
use tokio::sync::broadcast;

/// The server delivers blocks of about this length; also the floor of the added latency.
const FRAGMENT: Duration = Duration::from_millis(10);
/// ~0.6 s of 10 ms blocks before a listener lags and skips ahead.
const CHANNEL_CAPACITY: usize = 64;
/// How often to check whether anyone is still listening.
const IDLE_CHECK: Duration = Duration::from_secs(1);
/// Pulse commands are quick; this only guards against a wedged server.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(3);

/// Sent to each listener as the first (text) message.
#[derive(Debug, Clone, Serialize)]
pub struct AudioFormat {
    /// Always `pcm_s16le`: interleaved little-endian 16-bit samples.
    pub codec: &'static str,
    pub sample_rate: u32,
    pub channels: u8,
}

pub struct LiveAudio {
    /// One connection for the agent's lifetime: the crate's reactor thread doesn't end when a
    /// `Client` is dropped, so it's only replaced once it has disconnected. The lock also
    /// serializes starting and stopping the recording.
    client: tokio::sync::Mutex<Option<Client>>,
    running: Mutex<Option<Running>>,
}

struct Running {
    tx: broadcast::Sender<Bytes>,
    format: AudioFormat,
}

impl LiveAudio {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            client: Default::default(),
            running: Mutex::new(None),
        })
    }

    /// Joins the shared recording, starting it if needed.
    pub async fn subscribe(self: &Arc<Self>) -> Result<(AudioFormat, broadcast::Receiver<Bytes>)> {
        let mut client = self.client.lock().await;
        if let Some(running) = &*self.running.lock().unwrap() {
            return Ok((running.format.clone(), running.tx.subscribe()));
        }
        let (tx, rx) = broadcast::channel(CHANNEL_CAPACITY);
        let mut fresh = false;
        let (stream, format) = loop {
            let c = match &*client {
                Some(c) => c.clone(),
                None => {
                    fresh = true;
                    client.insert(connect()?).clone()
                }
            };
            match start(&c, tx.clone()).await {
                Ok(started) => break started,
                // PipeWire restarted since the last listener: reconnect once.
                Err(e) if !fresh && disconnected(&e) => {
                    tracing::info!("audio: reconnecting ({e:#})");
                    *client = None;
                }
                Err(e) => return Err(e),
            }
        };
        tracing::info!(
            "audio: recording {} Hz, {} ch",
            format.sample_rate,
            format.channels
        );
        *self.running.lock().unwrap() = Some(Running {
            tx: tx.clone(),
            format: format.clone(),
        });
        drop(client);

        let this = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(IDLE_CHECK).await;
                // Checked under the start lock, so a listener arriving now either joined this
                // recording already or waits and starts a new one.
                let _client = this.client.lock().await;
                if tx.receiver_count() > 0 {
                    continue;
                }
                *this.running.lock().unwrap() = None;
                let _ = tokio::time::timeout(COMMAND_TIMEOUT, stream.delete()).await;
                tracing::info!("audio: stopped");
                return;
            }
        });
        Ok((format, rx))
    }
}

async fn start(
    client: &Client,
    tx: broadcast::Sender<Bytes>,
) -> Result<(pulseaudio::RecordStream, AudioFormat)> {
    let server = timeout(client.server_info()).await.context("server info")?;
    let sink_name = server.default_sink_name.context("no default sink")?;
    let sink = timeout(client.sink_info_by_name(sink_name))
        .await
        .context("default sink")?;
    let source = sink
        .monitor_source_index
        .context("default sink has no monitor")?;
    let sample_spec = SampleSpec {
        format: SampleFormat::S16Le,
        channels: sink.channel_map.num_channels(),
        sample_rate: sink.sample_spec.sample_rate,
    };
    let fragment = (sample_spec.sample_rate as f64 * FRAGMENT.as_secs_f64()) as u32
        * u32::from(sample_spec.channels)
        * 2;
    let params = RecordStreamParams {
        sample_spec,
        channel_map: sink.channel_map,
        source_index: Some(source),
        buffer_attr: BufferAttr {
            fragment_size: fragment,
            ..Default::default()
        },
        flags: StreamFlags {
            adjust_latency: true,
            ..Default::default()
        },
        cvolume: Some(protocol::ChannelVolume::norm(sample_spec.channels)),
        ..Default::default()
    };
    // Runs on the client's reactor thread; no receivers (between listeners) is fine.
    let sink_fn = move |data: &[u8]| {
        let _ = tx.send(Bytes::copy_from_slice(data));
    };
    let stream = timeout(client.create_record_stream(params, sink_fn))
        .await
        .context("record stream")?;
    let spec = *stream.sample_spec();
    if spec.format != SampleFormat::S16Le {
        let _ = stream.delete().await;
        return Err(anyhow!("server picked {:?} instead of s16le", spec.format));
    }
    let format = AudioFormat {
        codec: "pcm_s16le",
        sample_rate: spec.sample_rate,
        channels: spec.channels,
    };
    Ok((stream, format))
}

fn connect() -> Result<Client> {
    Client::from_env(c"FrameMate").context("connecting to PipeWire's PulseAudio socket")
}

fn disconnected(e: &anyhow::Error) -> bool {
    e.chain().any(|e| {
        matches!(
            e.downcast_ref::<ClientError>(),
            Some(ClientError::Disconnected | ClientError::Io(_))
        ) || e.downcast_ref::<tokio::time::error::Elapsed>().is_some()
    })
}

async fn timeout<T>(f: impl Future<Output = Result<T, ClientError>>) -> Result<T> {
    Ok(tokio::time::timeout(COMMAND_TIMEOUT, f)
        .await
        .context("timed out")??)
}
