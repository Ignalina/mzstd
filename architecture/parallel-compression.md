# Parallel compression

`compressor::parallel` (with `std`) compresses one frame with tasks that the
caller runs on its own threads or executor. It does not spawn threads. The
frame is a standard Zstandard frame that any decoder accepts. Its bytes
depend only on the configuration, the segment size and, for streams, the
declared size and the flushes. They do not depend on the task count, the window
or the order that tasks run in. They are **not** the reference's. They match
neither the serial encoder's frame nor the frame of zstd's multithreaded mode
(ZSTDMT).

## Modules

```mermaid
graph TD
    Public["parallel (public): SegmentSize, TaskCount, ParallelConfig, ParallelCompressor, ScopedParallelBatch, OwnedParallelBatch"] --> PCore["parallel::core (private): FramePlan, compress_segment, compress_serial, EnginePool"]
    Source["parallel::source (public): RandomAccessSource, ArcBytesSource, SeekSource, FileSource, SourceIdentity"] --> PSource["parallel::core::source (private): Input, SharedSource, SeekReader"]
    Public --> PSource
    Session["parallel::session (public): ParallelEncoderSession(Owned), ParallelTaskQueue, OwnedParallelTask, statuses"] --> Stream["parallel::core::stream (private): Stream, Shared queue, StreamTask, Sink"]
    IO["parallel::io (public): ParallelEncoderWriter, ParallelEncoderReader"] --> Session
    Error["parallel::error (public): ParallelEncodeError, SourceIoError, io::Error conversion"]
    Stream --> PCore
    PCore --> Engine[compressor::core::cctx::Engine]
    PCore --> Serial[compressor::core::compress_once_into]
    IO --> Parts["compressor::io::EncoderReaderParts"]
```

| Type | Role |
| --- | --- |
| `SegmentSize` | 64 KiB to 256 MiB, default 4 MiB: the input each segment covers. |
| `TaskCount` | 1 to 65536: how many tasks a slice batch is cut into, or a stream's window. |
| `ParallelConfig` | The segment size. |
| `ParallelCompressor` | An `EncoderConfig`, a `ParallelConfig` and a pool of idle engines shared with its tasks. |
| `ScopedParallelBatch` / `ScopedParallelTask` | A whole input, borrowed for a scope or read from a source. Each task compresses a run of consecutive segments. |
| `OwnedParallelBatch` | `ScopedParallelBatch<'static>`, from `prepare_source`. Its tasks own a shared source handle and run on detached threads. |
| `RandomAccessSource` | `len`, `read_exact_at(offset, dst)` and an optional `identity`. It is `Send + Sync + 'static`. |
| `ArcBytesSource` / `SeekSource` / `FileSource` | In this order: shared immutable bytes, a `Read + Seek` reader behind a mutex, and a regular file read with positional reads. |
| `SourceIdentity` / `SourceIoError` | In this order: a source's version token, and a source's `io::Error`, shared so `ParallelEncodeError` stays `Clone + Eq`. |
| `ParallelEncoderSession` / `ParallelEncoderSessionOwned` | Input that arrives in chunks. The session borrows or owns the compressor and wraps one `core::Stream`. |
| `ParallelTaskQueue` / `OwnedParallelTask` / `ParallelTasks` | The stream's queue handle, its `'static` tasks and the blocking iterator over them. |
| `ParallelEncoderStatus` / `ParallelProgress` | What one `process` call did and what the session needs next. |
| `ParallelEncoderWriter` / `ParallelEncoderReader` | `std::io` adapters over a borrowed session. |

## Frame layout

```mermaid
flowchart LR
    H[frame header from FramePlan] --> S1["segment 1 blocks (none last)"]
    S1 --> S2["segment 2 blocks"]
    S2 --> Sn["… segment n blocks"]
    Sn --> E["empty last block"]
    E --> C["XXH64 checksum (optional)"]
```

`FramePlan::new` resolves the parameters once for the whole frame, with the
total size when it is known. Thus every segment shares the window, strategy
and block size. `header` is `ZSTD_writeFrameHeader` without a dictionary.
`epilogue` writes an empty last block and, if enabled, the checksum of the
whole input. If an input fits in one segment, `compress_serial`
(`compress_once_into`) compresses it instead. This is the same as
`Compressor::compress`.

## Segments

```mermaid
sequenceDiagram
    participant T as task
    participant E as Engine (from the pool)
    T->>E: begin(plan.applied, checksum off, size unknown)
    alt lazy, lazy2, btlazy2
        T->>E: compress_continue(overlap) — header and blocks, discarded
        T->>E: entropy tables reset
    else every other strategy
        T->>E: load_prefix(overlap): window + tables, nothing written
        T->>E: compress_continue(empty) — frame header, discarded
    end
    T->>E: repeat offsets invalidated (ZSTD_invalidateRepCodes)
    T->>E: compress_continue(segment, not last) into the task's output
    E-->>T: the segment's blocks
    T->>T: return engine to the pool
```

A segment may reach back into the `overlap` bytes before it. The overlap is an
eighth of the window. For btultra and btultra2 it is the whole window, because
their frames gain the most from distant history. The segment size does not cap
the overlap. Thus at level 22 (a 128 MiB window) a segment primes itself with up
to 128 MiB of earlier input.

How a segment primes itself depends on the strategy
(`FramePlan::compresses_overlap`). Measurement (`benches/parallel.rs`
`parallel-corpora`) decided this choice:

```mermaid
flowchart TD
    S{strategy} -->|fast, dfast, greedy, btopt, btultra, btultra2| L["load_prefix: insert the overlap into the tables"]
    S -->|lazy, lazy2| C1["compress the overlap, discard it: the lazy finders skip ahead through input that does not match, a load inserts every position"]
    S -->|btlazy2| C2["compress the overlap, discard it: compression sorts the tree lazily, a load sorts all of it"]
```

The measurement used four threads, 4 MiB segments and 16 MiB inputs on an
i7-13700KF. The inputs were synthetic text, binary, random and mixed data, and
the 5 MiB of vendored zstd sources. It compared loading the overlap with
compressing the overlap:

- Levels 18-22: loading was 15-27% faster, with frames 0.01-0.09% larger
  (0.25-0.27% on the binary corpus). The frames are larger because a compressed
  overlap left the optimal parser's statistics primed for the segment's first
  block, and a loaded overlap does not.
- Levels 1-5 and 16-17: loading was up to 27% faster at levels 1-5 (random input
  at level 1) and 1-7% faster at levels 16-17. The frames were within 0.12% of
  those from compressing the overlap.
- lazy, lazy2 and btlazy2: loading made lazy and lazy2 up to three times slower
  on random input, and btlazy2 9% slower on text. Thus those strategies keep
  compressing the overlap.

Fast and dfast load every third position (`ZSTD_dtlm_fast`), as ZSTDMT does.
The full load only fills empty slots, and a pooled engine keeps stale entries.
Thus a full load would make a segment depend on the engine's history.

`Engine::load_prefix` loads the overlap the way ZSTDMT primes a job
(`ZSTD_compressBegin_advanced_internal` with a raw-content prefix,
`ZSTD_dtlm_fast` and `forceWindow`). `load_dictionary_content` makes the
bytes history in the window. It inserts them into the match finder's tables
(and LDM's, when enabled) without compressing them. The prefix remains
subject to the window like any input. Overlap and segment are one slice, so
the segment continues the prefix contiguously and the noDict finders run.

The segment starts with empty entropy tables and repeat offsets that match
nothing. Thus its first block refers to nothing that the decoder has not seen.
Matches into the overlap stay valid, because the decoder holds those bytes
as the previous segment's output.

## Scoped batches

`prepare_slice(input, tasks)` plans a whole borrowed input.
`prepare_source(source, tasks)` plans an input read from a `RandomAccessSource`
(see [sources](#sources)). Both go through one private `prepare` over a
`core::Input` (`Slice(&[u8])` or `Source(Arc<dyn RandomAccessSource>)`) and
its length:

```mermaid
flowchart TD
    A{input fits in one segment?} -->|yes| S[one serial task: compress_serial, same bytes as Compressor::compress]
    A -->|no| B[split segments into at most `tasks` contiguous runs]
    B --> T[ScopedParallelTask per run]
    T --> F["finish / finish_into: run untaken tasks, order slots by index, assemble"]
```

Each task pushes `(index, result)` into a shared slot list exactly once. It
does this when it runs. If it does not run to its end, its `Drop` does this in
one of two cases:

- The task was dropped before it ran (`TaskAbandoned`).
- The task unwinds while it runs (`TaskPanicked`). The panic still propagates,
  and the engine that the task held is discarded instead of returned.

`finish` runs any task that the caller did not take, orders the slots by index
and assembles the frame. The first failing slot becomes `BatchFailed(cause)` and
leaves `out` untouched. A slot count short of the task count (a task leaked with
`mem::forget`) is `InvalidState`. `compress` is `prepare_slice` with one task,
which `finish` runs on the calling thread.

For a source, `finish` then does two more steps:

- It checks that the source's length and identity still equal those recorded at
  planning. If not, the error is `SourceChanged`, or `SourceMetadata` when the
  length cannot be read.
- For a frame with a checksum, it reads the source once more in segment-sized
  chunks to hash it.

Both happen before `out` is touched, so a failure leaves `out` as it was.

## Sources

```mermaid
sequenceDiagram
    participant Caller
    participant Compressor as prepare_source
    participant Input as core::Input::Source
    participant Task
    participant Source as RandomAccessSource
    Caller->>Compressor: source.into() as Arc<S>
    Compressor->>Input: Arc<SharedSource<S>> as Arc<dyn RandomAccessSource>
    Input->>Source: len(), identity() — planning snapshot
    Compressor-->>Caller: OwnedParallelBatch ('static tasks)
    Caller->>Task: run on any thread
    loop each segment of the task
        Task->>Source: read_exact_at(segment start − overlap, buffer)
        Task->>Task: compress_segment(overlap + segment)
    end
    Caller->>Compressor: finish
    Compressor->>Source: len(), identity() — equal to the snapshot?
    opt checksum
        Compressor->>Source: read_exact_at per segment, into XXH64
    end
```

`prepare_source<S: RandomAccessSource + ?Sized, T: Into<Arc<S>>>` converts
the argument once. The private `SharedSource<S>` bridge lets an unsized `S`
(`dyn RandomAccessSource`) become the batch's `Arc<dyn RandomAccessSource>`.
Tasks clone that handle, never the bytes. For an `Arc` argument or a custom
conversion, the caller may need to name `S`, because `Into<Arc<S>>` admits more
than one target.

A task reads each segment together with its overlap into one buffer. The buffer
grows with `Vec::resize` and is reused across the task's segments. Thus a source
batch holds at most one overlap plus one segment per running task. The serial
fallback reads the whole (at most one-segment) source. A read failure is
`SourceRead { segment }`, reported as the task's result. A panic inside the
source unwinds the task like any other panic (`TaskPanicked`).

The frame of a source batch is byte-identical to that of `prepare_slice` over
the same bytes.

The source types work as follows:

- `ArcBytesSource` wraps `Arc<[u8]>`. A range past the end is
  `UnexpectedEof`.
- `SeekSource<R>` (`R: Read + Seek + Send`, not `Sync`) holds the reader in
  `core::SeekReader`'s mutex. `len` seeks to the end. Each read seeks to
  its absolute offset and `read_exact`s under one lock, so tasks never see a
  cursor that another task moved. A panic inside the reader poisons the mutex,
  and later calls fail with an I/O error. `SeekSource` has no identity.
- `FileSource` reads with `FileExt::read_at` (Unix) or `seek_read`
  (Windows), and it retries `Interrupted` and short reads. Other platforms
  return `Unsupported`. It accepts regular files only. Its identity is the
  length, modification time and, on Unix, device, inode and change time. The
  identity catches most rewrites but not every in-place write.

## Streaming sessions

`start(stream, window)` and `into_session(stream, window)` build a
`core::Stream` and its first `QueueHandle`. The borrowed session holds the
compressor's borrow only as a `PhantomData`. The stream itself holds what it
needs: `RequestedParams`, the `FramePlan`, the segment size and a clone of
the engine pool. Thus both sessions share one state machine.

```mermaid
classDiagram
    class Stream {
        flight: VecDeque~Entry~
        filling: Vec~u8~ (history + segment)
        history: usize
        in_flight: usize
        window: usize
        fragments: bool
        phase: Phase
        +process(input, Sink, Operation) ParallelProgress
        +wait()
    }
    class Shared {
        state: Mutex~QueueState~
        ready: Condvar
        completed: Condvar
    }
    class QueueState {
        tasks: VecDeque~StreamTask~
        done: Vec~(segment, result)~
        closed: bool
        cancelled: bool
        handles: usize
    }
    class StreamTask {
        work: Fragment | Serial
        data: Vec~u8~
        segment: u64
        +run()
    }
    Stream --> Shared
    Shared --> QueueState
    QueueState --> StreamTask
    StreamTask --> Shared : publishes once
    QueueHandle --> Shared
```

### Input and dispatch

`filling` starts with `history`, the last `overlap` bytes of earlier input. The
segment that is being gathered follows. `accept` copies input until a segment
is full. A full segment becomes a `Fragment` task whose data is the whole
`filling` (moved, not copied). The new `filling` is seeded with the tail that
the next segment may reach into. The frame header precedes the first fragment
as an inline output entry.

Dispatch stops when `in_flight` reaches the window. `in_flight` counts the parts
with a task that are queued, running or not fully delivered. The rest of the
input is left unconsumed.

A full **first** segment is not dispatched until a following byte or an `End`
arrives. The reason is that a frame that turns out to fit in one segment takes
the batch's serial fallback. In that fallback, `End` with no fragment queued
compresses the whole input as one `Serial` task, or inline when the input is
empty. This holds with and without a declared size. Without a declared size, a
multi-segment stream resolves its plan for an unknown size, so its frame differs
from the batch's.

### Ordered delivery and status

```mermaid
flowchart TD
    P[process] --> C{failed?}
    C -->|yes| F[Err StreamFailed cause]
    C -->|no| K["collect: move published results into entries; fail if the first entry not yet compressed is a failure"]
    K --> D1["drain Done entries in order into the Sink"]
    D1 --> O{phase Open?}
    O -->|yes| A["accept input; on all consumed: Flush dispatches the partial segment, End runs begin_finish"]
    A --> D2[drain again]
    O -->|no| S
    D2 --> S{status}
    S -->|front entry Done| NO[NeedsOutput]
    S -->|Finishing and nothing left| FIN["Finished: close the queue"]
    S -->|Open, all consumed, and Continue / Flush fully delivered| NI[NeedsInput]
    S -->|otherwise| PE[Pending]
```

`process` never blocks. `Sink` is implemented for `[u8]` and
`[MaybeUninit<u8>]`, so `process` and `process_uninit` are two
instantiations of one function. They give the same bytes, counts, statuses and
errors, and a caller may mix them. Delivery only writes `output[..produced]`.

`begin_finish` checks a declared size. It then chooses the serial fallback, or
it queues the last partial segment followed by the epilogue. If the window is
full, a later `End` tries again to queue that segment. `Flush` queues the
partial segment early, which moves every later segment boundary. `Flush` reports
`NeedsInput` only when nothing is gathered or in flight.

`wait` returns at once when a result was published since the last
collection or when nothing runs. Otherwise it sleeps on `completed` until a
task publishes. Every task publishes exactly once, so a running part always
ends a wait.

### Lifecycle

```mermaid
stateDiagram-v2
    [*] --> Open: start / into_session (stream, window)
    Open --> Open: process Continue / Flush — accept, dispatch, deliver
    Open --> Finishing: End — last part and epilogue queued
    Open --> Failed: size mismatch, task failure, closed queue
    Finishing --> Finishing: deliver; Pending while parts run
    Finishing --> Finished: last byte delivered — queue closed
    Finishing --> Failed: task failure
    Failed --> Failed: every call returns StreamFailed(cause)
    Finished --> Finished: process returns Finished, consumes nothing
```

### Queue, cancellation and failures

`QueueHandle::recv` blocks on `ready` until a task is queued or the queue
closes. `try_recv` (`next_task`) does not block.

The stream closes the queue with `cancelled` set when the stream finishes,
fails or is dropped. This has three results:

- Queued tasks are dropped. Each publishes `TaskAbandoned`, outside the lock.
- Executors' loops end.
- A task taken before the close skips its work.

Dropping the last handle closes the queue without cancelling. Queued tasks
report `TaskAbandoned`, and the next dispatch fails with `TaskQueueClosed`.
Thus the session fails instead of waiting forever. Tasks that executors took
before the close remain theirs and must still be run or dropped. Dropping every
handle cannot resolve a task held forever.

Stopping executors is not itself an error, and there is no timeout. `wait` can
block indefinitely if a needed task stays queued. It can also block indefinitely
if an executor holds the task and does not run or drop it. The blocking adapters
wait the same way. Thus the reader's `read` and the writer's `write`, `flush`,
`try_finish` and `finish` can block too.

Executors must stay able to run until finishing returns. A bounded pool must
leave capacity for the tasks. It must not fill every worker with callers that
wait for the tasks.

A `StreamTask` publishes from `run`, or from `Drop` with `TaskAbandoned`
(never ran) or `TaskPanicked` (unwound, and its engine is dropped). `collect`
fails the stream only when the first entry that is not yet compressed is a
failure. Thus the reported cause is the first failing segment in input order,
whatever order tasks finished in. Failures are wrapped as
`StreamFailed(Arc<cause>)`, and every later call repeats this error.

## I/O adapters

`ParallelCompressor::writer(sink, stream, window)` and
`reader(source, stream, window)` return the adapter beside the queue, as
`start` does. Both own only buffering. Every decision belongs to the session,
so they produce the session's bytes.

```mermaid
sequenceDiagram
    participant U as caller
    participant W as ParallelEncoderWriter
    participant S as session
    participant X as executor thread
    U->>W: write(buf)
    W->>W: drain outbox to sink (errors returned, nothing consumed)
    loop until some input is accepted
        W->>S: process(buf, outbox, Continue)
        alt consumed > 0
            W->>W: drain (a sink error waits for the next call)
            W-->>U: Ok(consumed)
        else window full
            W->>W: drain
            W->>S: wait() if nothing was delivered
            X-->>S: task completes
        end
    end
```

- The writer keeps compressed bytes in a 128 KiB outbox until the sink takes
  them. Thus short writes, `Interrupted`, `WouldBlock` and sink errors lose
  nothing.
  - `Write::flush` is `Operation::Flush` followed by the sink's flush.
  - `try_finish` repeats `End` and waits whenever a step delivered nothing.
  - `finish` returns the adapter inside `FinishError` for a retry. The session
    is boxed so `FinishError<Self>` stays small.
- The reader fills a 128 KiB buffer from the source. It calls `process` with
  `Continue` (or `End` after the source's end) straight into the caller's
  slice. It waits when the session is `Pending` with nothing produced.
  `into_parts` returns the source and the bytes read but not accepted as
  `EncoderReaderParts`.
- Both block in `wait`, so the queue must run on other threads.

## Errors

`ParallelEncodeError` is `#[non_exhaustive]`:

| Variant | When |
| --- | --- |
| `Encode(EncodeError)` | A segment or serial frame failed in the engine (a core bug for valid input). |
| `InputSizeMismatch { declared, actual }` | A stream's input contradicts its declared size. |
| `InvalidState` | A batch task never reported (leaked). |
| `BatchFailed(Arc<cause>)` | A batch task failed. The cause is that of the first failing task. |
| `StreamFailed(Arc<cause>)` | A stream failed, on this call or earlier. |
| `TaskQueueClosed` | Every queue handle was dropped and the stream had a task to queue. |
| `TaskAbandoned { segment }` | A task was dropped without running. |
| `TaskPanicked { segment }` | A task unwound while running. |
| `SourceMetadata(SourceIoError)` | A source's length could not be read, at `prepare_source` or at `finish`. |
| `SourceRead { segment, source }` | A source read failed in a task (inside `BatchFailed`) or while hashing for the checksum. |
| `SourceChanged` | A source's length or identity differs at `finish` from planning. |

`From<ParallelEncodeError> for io::Error` keeps the error as the source. It
takes the kind of the root cause through `StreamFailed` and `BatchFailed`:

- `InvalidInput` for size mismatches and `Bound`
- `WriteZero` for `OutputTooSmall`
- a source failure's own kind
- `InvalidData` for `SourceChanged`
- `Other` otherwise

The conversion never produces `Interrupted` or `WouldBlock`, which `std::io`
would retry. The wrapped cause's source in the chain is the
`Arc<ParallelEncodeError>` itself. `SourceIoError` is transparent: it
displays as its `io::Error`, which `AsRef` reaches. Two `SourceIoError` values
compare equal when their kinds and messages do.

## Invariants

- Segment boundaries depend only on the segment size and the flushes. Thus the
  frame is the same for every task count, window, chunking and execution
  order. A stream with a declared size and no flush produces the batch frame.
  So does any stream whose input fits in one segment.
- Every task publishes exactly once (run, drop or unwind), so `wait` and
  batch assembly never wait for a task that cannot report.
- `in_flight <= window`. `filling` holds at most an overlap plus one segment,
  allocated once per segment at that size.
- `process` writes exactly `output[..produced]`.
- Engines are reused through the pool. Reuse does not change output (see
  [compressor](compressor.md#retention)). An engine that unwound is never
  returned.
- `tests/parallel.rs`, `tests/parallel_stream.rs`, `tests/parallel_io.rs`
  and the `parallel` fuzz target check these invariants. They also check that
  frames decode with the reference decoder.

## Known gaps

- Frames are not ZSTDMT-identical, and there is no job-size or overlap-log
  parameter. The frames differ for these reasons:
  - Segments are not ZSTDMT jobs.
  - LDM runs per segment rather than serially.
  - Overlaps follow their own sizes.
  - lazy, lazy2 and btlazy2 compress their overlap instead of loading it.
- Segment size does not follow the window as ZSTDMT's job size does. At
  levels 18-22 small segments each prime themselves with a whole window of
  earlier input, which can cost more than compressing the segment.
- The parallel compressor takes no dictionary.
- A stream copies its input into segments, and each part's blocks through
  the caller's buffer. The batch reads its slice in place. A source
  batch copies each segment and its overlap into a per-task buffer.
- A source batch with a checksum reads the source twice. Length and
  identity checks cannot prove a source unchanged, and there is no option to
  skip them (mbrotli's `SourceConsistency`).
- A task held by the caller and never run or dropped blocks `wait` forever.
- There is no `wait` with a timeout.
