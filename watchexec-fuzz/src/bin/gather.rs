//! Sends random events at random times, and checks the batches they arrive in.

use async_priority_channel as priority;
use notify_fuzz::{args::Args, rng::Rng};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::mpsc, time::Instant};
use watchexec::{Config, error::RuntimeError, filter::Filterer};
use watchexec_events::{Event, Priority, Source, Tag};
use watchexec_fuzz::gather::throttle_collect;

/// What the filter does with an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    Pass,
    Reject,
    Fail,
}

#[derive(Clone, Debug)]
struct Step {
    /// How long to wait before.
    gap: Duration,
    priority: Priority,
    filter: Filter,
    /// Change the throttle duration at the same time.
    throttle: Option<Duration>,
}

#[derive(Debug)]
struct ById(Vec<Step>);

fn event(id: usize) -> Event {
    Event {
        tags: vec![Tag::Source(Source::Filesystem), Tag::Process(id as u32)],
        metadata: HashMap::new(),
    }
}

fn id(event: &Event) -> usize {
    let Some(Tag::Process(id)) = event.tags.get(1) else {
        unreachable!()
    };
    *id as usize
}

impl Filterer for ById {
    fn check_event(&self, event: &Event, _: Priority) -> Result<bool, RuntimeError> {
        match self.0[id(event)].filter {
            Filter::Pass => Ok(true),
            Filter::Reject => Ok(false),
            Filter::Fail => Err(RuntimeError::Filterer {
                kind: "fuzz",
                err: "failed".into(),
            }),
        }
    }
}

#[derive(Default)]
struct Problems(HashSet<&'static str>);

fn run(steps: &[Step], first_throttle: Duration, busy: &[Duration], show: bool) -> Problems {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut problems = Problems::default();
        let config = Arc::new(Config::default());
        config.throttle(first_throttle);
        config.filterer(ById(steps.to_vec()));
        let (sender, receiver) = priority::bounded(4096);
        let (error_sender, mut errors) = mpsc::channel(64);
        tokio::spawn(async move { while errors.recv().await.is_some() {} });

        let begin = Instant::now();
        let sending = {
            let (config, steps) = (config.clone(), steps.to_vec());
            tokio::spawn(async move {
                let mut sent = vec![];
                for (index, step) in steps.iter().enumerate() {
                    tokio::time::sleep(step.gap).await;
                    if let Some(throttle) = step.throttle {
                        config.throttle(throttle);
                    }
                    sent.push(begin.elapsed());
                    sender.send(event(index), step.priority).await.unwrap();
                }
                // Keep it open until everything had time to arrive.
                tokio::time::sleep(Duration::from_secs(60)).await;
                sent
            })
        };

        // When each arrived, in which batch, and when the previous batch was done with.
        let mut arrived: Vec<(usize, Duration, usize)> = vec![];
        let mut ready = vec![];
        loop {
            ready.push(begin.elapsed());
            let batch = throttle_collect(
                config.clone(),
                receiver.clone(),
                error_sender.clone(),
                Instant::now(),
            )
            .await
            .unwrap();
            let Some(batch) = batch else { break };
            if batch.is_empty() {
                problems.0.insert("empty batch");
            }
            let number = ready.len() - 1;
            if show {
                let ids: Vec<_> = batch.iter().map(id).collect();
                println!("  at {:?}: {ids:?}", begin.elapsed());
            }
            arrived.extend(
                batch
                    .iter()
                    .map(|event| (id(event), begin.elapsed(), number)),
            );
            // The action handler takes some time.
            tokio::time::sleep(busy[number % busy.len()]).await;
        }
        let sent = sending.await.unwrap();

        for (index, step) in steps.iter().enumerate() {
            let times: Vec<_> = arrived.iter().filter(|(id, ..)| *id == index).collect();
            let expected =
                usize::from(step.priority == Priority::Urgent || step.filter == Filter::Pass);
            if times.len() < expected {
                problems.0.insert("lost");
            } else if times.len() > expected {
                problems.0.insert(if expected == 0 {
                    "should be filtered"
                } else {
                    "repeated"
                });
            }
            let Some((_, at, batch)) = times.first() else {
                continue;
            };
            // From when it could first be read.
            let waited = *at - sent[index].max(ready[*batch]).min(*at);
            let longest = steps
                .iter()
                .filter_map(|step| step.throttle)
                .chain([first_throttle])
                .max()
                .unwrap();
            let allowed = if step.priority == Priority::Urgent {
                Duration::ZERO
            } else {
                longest
            };
            // Tokio's clock counts in milliseconds.
            if waited > allowed + Duration::from_millis(2) {
                problems.0.insert(if step.priority == Priority::Urgent {
                    "urgent, but late"
                } else {
                    "late"
                });
            }
        }
        for pair in arrived.windows(2) {
            let ((a, ..), (b, ..)) = (pair[0], pair[1]);
            if a > b && steps[a].priority == steps[b].priority {
                problems.0.insert("out of order");
            }
        }
        problems
    })
}

fn main() {
    let mut args = Args::from_env();
    let runs = args.value("--runs", 100_000u64);
    let first = args.value("--seed", 1u64);
    let show = args.value("--show", 1usize);
    args.finish();

    let mut counts: HashMap<&str, (u64, Option<Vec<Step>>)> = HashMap::new();
    for seed in first..first + runs {
        let mut rng = Rng::new(seed);
        let throttles = [0, 1, 50, 50, 200].map(Duration::from_millis);
        let steps: Vec<Step> = (0..1 + rng.below(12))
            .map(|_| Step {
                gap: Duration::from_millis(match rng.below(6) {
                    0..=2 => 0,
                    3 => rng.below(5),
                    4 => 45 + rng.below(10),
                    _ => rng.below(300),
                }),
                priority: match rng.below(12) {
                    0 => Priority::Low,
                    1 => Priority::High,
                    2 => Priority::Urgent,
                    _ => Priority::Normal,
                },
                filter: match rng.below(8) {
                    0 => Filter::Fail,
                    1 | 2 => Filter::Reject,
                    _ => Filter::Pass,
                },
                throttle: (rng.below(20) == 0).then(|| *rng.pick(&throttles)),
            })
            .collect();
        let throttle = *rng.pick(&throttles);
        let busy: Vec<_> = (0..4)
            .map(|_| Duration::from_millis(*rng.pick(&[0, 0, 10, 100])))
            .collect();
        for problem in run(&steps, throttle, &busy, false).0 {
            let (count, example) = counts.entry(problem).or_default();
            *count += 1;
            if example.as_ref().is_none_or(|old| steps.len() < old.len()) {
                *example = Some(steps.clone());
            }
        }
    }
    println!("{runs} runs");
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
    for (problem, (count, example)) in &counts {
        println!("{count:>8} {problem}");
        for step in example.iter().flatten().take(show * 12) {
            println!("           {step:?}");
        }
    }
    if counts.is_empty() {
        println!("no problems");
    }
}
