# RFC-019: IaC Task and Flow System <!-- omit in toc -->

[![PR](https://img.shields.io/github/pulls/detail/state/kamu-data/open-data-fabric/131?label=PR)](https://github.com/kamu-data/open-data-fabric/pull/131)

**Start Date**: 2026-09-10\
**Published Date**: 2026-09-22

**Specs**:
- [Tasks and Flows](../specs/automation/tasks-and-flows.md)

**Authors**:
- [Sergii Mikhtoniuk](mailto:smikhtoniuk@kamu.dev), [Kamu](https://kamu.dev)
- [Sergiy Zaychenko](mailto:sergiy.zaychenko@kamu.dev), [Kamu](https://kamu.dev)


**Compatibility**:
- [X] Backwards-compatible
- [ ] Forwards-compatible


## Summary <!-- omit in toc -->
This RFC proposes a new set of resources to define and control workload scheduling and execution within ODF nodes.

## Table of Contents <!-- omit in toc -->

- [Current Prototype Implementation in Kamu](#current-prototype-implementation-in-kamu)
- [Proposed IaC-based System](#proposed-iac-based-system)
  - [Task](#task)
    - [Task Types](#task-types)
  - [`FlowRun`](#flowrun)
  - [`Flow`](#flow)
    - [Target Selector](#target-selector)
  - [`FlowTrigger`](#flowtrigger)
  - [Authorization](#authorization)
- [Appendix A: Flow System Prototype in Kamu](#appendix-a-flow-system-prototype-in-kamu)
- [Appendix B: Collaboration Scenarios](#appendix-b-collaboration-scenarios)
  - [Own Resources](#own-resources)
  - [Resources of Another User](#resources-of-another-user)
  - [Resources of an Organization](#resources-of-an-organization)
  - [Flow-spawned and System Tasks](#flow-spawned-and-system-tasks)
- [Appendix C: Placement and Principal Options](#appendix-c-placement-and-principal-options)
  - [Option A: Always Target Owner](#option-a-always-target-owner)
  - [Option B: Always Creator](#option-b-always-creator)
  - [Option C: Always Target Owner, with Creator as Principal](#option-c-always-target-owner-with-creator-as-principal)
  - [Option D: Creator Picks Placement, Owner as Principal](#option-d-creator-picks-placement-owner-as-principal)
  - [Option E: Creator Picks Placement, Admission Check, Scoped Execution](#option-e-creator-picks-placement-admission-check-scoped-execution)
  - [Comparison](#comparison)

## Current Prototype Implementation in Kamu
Kamu has been the testing bed for the initial implementation of the task and flow systems. Current design is presented in [Appendix A](#appendix-a-flow-system-prototype-in-kamu).

The current prototype system has a few design issues:
- Flows are closely coupled with datasets - we'll need them to work with many other types of resources
- It exposes an ever growing GQL API surface that has to be updated when adding new flow types
- It is not extensible and would not allow custom plug-in flow types
- Flows consist of one workload only and cannot chain multiple steps (e.g. compact then GC)


## Proposed IaC-based System
We propose to define a new Tasks & Flows system on the core ODF level that builds on the [Resource Framework](./018-iac-resource-framework.md) and allows defining and scheduling workloads in a generic, extensible way.


### Task
Building in a bottom-up order, we define the `Task` resource. `Task` represents a single unit of work, from intent through execution to its outcome.

`Task` resource `spec` captures the **intent**: the target resource and the operation kind with high-level parameters. This is what a human operator or a `FlowRun` controller writes when creating a task. Spec is stable, human-readable, and never rewritten.

Tasks are executed by **workers**. Every worker specializes in one task type and pulls the next task of that type from the node's **queue**, which schedules and prioritizes tasks. The worker then advances the task through the steps its type requires - e.g. fetching data for an ingest, or elaborating the execution plan of a transform, requesting an engine and dispatching the plan to it - and commits the result. As it progresses, the worker records the state of the task in type-specific status conditions. For example, the **execution plan** - with fully resolved paths, offsets, schemas, and all other inputs - is written into the `TaskPlan` condition.

The `TaskStatus` lifecycle proceeds through the following phases:
- **Pending** — task created; node is validating its inputs and resolving what is needed to schedule it (e.g. the engine a transform uses)
- **Queued** — task is waiting in the queue for a worker
- **Running** — a worker has claimed the task and is executing it, including the commit
- **Finished** — terminal; `TaskOutcome` condition is either `Success`, `Failed`, `NoOp` or `Cancelled`, and the task resource is deleted (see below).

The resource `phase` reflects the work of the **task controller**, whose job is to admit the task: validate its inputs, resolve what is needed to schedule it, and put it into the queue. `phase: Ready` means the task was admitted, while `phase: Failed` means it was rejected - in which case the controller also sets an unrecoverable `Failed` outcome. Execution is reported separately by workers in the `TaskStatus` condition, so an admitted task stays in `phase: Ready` whatever its `TaskStatus` is, until it is deleted.

Example of a task as created by a `FlowRun` controller (spec describes only the intent, no plan yet):
```yaml
$schema: https://opendatafabric.org/schemas/tasks/v1alpha1/Task
headers:
  ownerReferences:
    - FlowRun:c27331ce-ce88-4ff9-8c5a-4ce8107cc03f  # ResourceRef of the FlowRun that spawned this task
spec:
  kind: Transform
  target: Dataset:sergiimk/foo  # ResourceRef
```

Task resources are **deleted as soon as they finish**, so the existing tasks are exactly the work that is pending, queued, or running. Deleted tasks **stay readable** for a configurable retention period (e.g. 10 days) before being purged. This allows the UI and operators to inspect recent runs.

Example of the same task after planning and execution:
```yaml
$schema: https://opendatafabric.org/schemas/tasks/v1alpha1/Task
headers:
  id: a1b2c3d4-1111-2222-3333-444444444444
  name: task-a1b2c3d4-1111-2222-3333-444444444444
  ownerReferences:
    - FlowRun:c27331ce-ce88-4ff9-8c5a-4ce8107cc03f  # ResourceRef of the FlowRun that spawned this task
  deletedAt: 2026-09-11T02:23:41Z  # Deleted upon completion, readable until the retention period ends
spec:
  kind: Transform
  target: Dataset:sergiimk/foo  # ResourceRef
status:
  phase: Deleted  # Deleted upon completion; execution is reported in `TaskStatus`
  observedGeneration: 1
  conditions:
    https://opendatafabric.org/schemas/tasks/v1alpha1/TaskStatus: Finished  # Pending / Queued / Running / Finished
    # Auth actions that will attenuate the principal token (see Authorization)
    https://opendatafabric.org/schemas/tasks/v1alpha1/TaskAuthActions:
      actions:
        - action: https://opendatafabric.org/schemas/datasets/v1alpha1/actions/Write
          object: Dataset:sergiimk/foo
        - action: https://opendatafabric.org/schemas/datasets/v1alpha1/actions/Read
          object: Dataset:sergiimk/bar  # Transform input dataset
    https://opendatafabric.org/schemas/tasks/v1alpha1/TaskPlan:
      kind: TransformPlan
      datasetId: did:odf:fed0..17bf
      systemTime: 2026-09-11T02:22:52Z
      queryInputs:
        - datasetId: did:odf:fed0..685b
          offsetInterval:
            start: 0
            end: 399493
          dataPaths:
            - s3://repo/f162..8a9f/data/0a..fa
      transform:
        kind: Sql
        query: SELECT ... FROM ...
      newDataPath: s3://repo/f162..8a9f/data/...
      newCheckpointPath: s3://repo/f162..8a9f/checkpoint/...
    https://opendatafabric.org/schemas/tasks/v1alpha1/TaskOutcome:
      kind: Success  # Success / Failed / NoOp / Cancelled
      result:
        kind: TransformResult
        newBlockHash: f162..f008
        newOffsetInterval:
          start: 0
          end: 1050
        newWatermark: 2023-04-15T00:00:00Z
```

Note that a task may finish with a `NoOp` outcome and no `TaskPlan` if the worker realizes there is nothing to do (e.g. no new data to process).

A `Failed` outcome describes the error and tells whether it is **recoverable**, i.e. whether retrying the task could succeed. Recoverable failures (e.g. a network error) can be retried by the flow according to its `retryPolicy`, while unrecoverable ones (e.g. an invalid query) would fail the same way again. Type-specific details of the error are carried in `error`:
```yaml
https://opendatafabric.org/schemas/tasks/v1alpha1/TaskOutcome:
  kind: Failed
  message: Input dataset was compacted since the last transformation
  recoverable: false
  error:
    kind: InputDatasetCompacted
    inputDataset: Dataset:sergiimk/sensor-temp
```

Deleting a task that has not finished yet **cancels** it when possible. Until its outcome is recorded, a task being deleted remains visible in `phase: Deleting`.



#### Task Types
The following task types will be initially supported.

`Ingest` - fetches data from a source and appends it to a dataset.

```yaml
kind: Ingest
target: Dataset:sergiimk/sensor-temp  # optional: defaults to the flow-level target
source: Source:sergiimk/sensor-temp-http  # ResourceRef to the Source resource
targetRecordsPerSlice: 10000  # optional: target number of records to ingest per slice
```

`Transform` - executes transformation of data defined in a derivative dataset.

```yaml
kind: Transform
target: Dataset:sergiimk/sensor-temp-daily  # ResourceRef to the derivative dataset
```

`SyncFrom` - pulls new blocks from a remote dataset into a local dataset.

```yaml
kind: SyncFrom
target: Dataset:sergiimk/sensor-temp  # optional: defaults to the flow-level target
source:
  url: odf+https://node.example.com/acme/sensor-temp  # scheme selects the transfer protocol
  auth:  # optional
    kind: Bearer
    token: SecretSet:acme-node#accessToken  # ValueRef
force: false  # optional: overwrite the local dataset even if histories have diverged
```

`SyncTo` - pushes new blocks of a local dataset to a remote dataset.

```yaml
kind: SyncTo
target: Dataset:sergiimk/sensor-temp  # optional: defaults to the flow-level target
destination:
  url: s3://my-bucket/datasets/sensor-temp/
  auth:
    kind: Aws
    region: us-west-2
    accessKey: SecretSet:my-aws-secrets#accessKey  # ValueRef
    secretKey: SecretSet:my-aws-secrets#secretKey  # ValueRef
force: false  # optional: overwrite the remote dataset even if histories have diverged
createIfNotExists: true  # optional: create the remote dataset if it does not exist
```

Sync endpoints support the following `auth` kinds:
- `Bearer` - passes a token, e.g. an access token of a remote ODF node
- `Aws` - credentials for AWS or an AWS-compatible object storage
- `Headers` - custom request headers with values referencing `VariableSet`s and `SecretSet`s

Note that the execution plan of a sync task carries references to secrets and never their values - these are resolved only during execution.

`Compaction` - compacts data files in matching datasets to improve query performance.

```yaml
kind: Compaction
target: Dataset:sergiimk/sensor-temp  # ResourceRef to the dataset to compact
maxSliceSize: 100MiB     # optional: target maximum size of each compacted data slice
maxSliceRecords: 10000   # optional: target maximum number of records per slice
```

`Reset` - moves a block reference of a dataset to an earlier block, discarding the history that follows it.

```yaml
kind: Reset
target: Dataset:sergiimk/sensor-temp  # ResourceRef to the dataset to reset
ref: head  # optional: block reference to reset, defaults to `head`
newBlockHash: f162..8a9f  # optional: block the reference will point to, defaults to the `Seed` block
oldBlockHash: f162..f008  # optional: expected current block, task fails if the reference has moved
```

`GarbageCollection` - removes unreferenced data files from matching datasets.

```yaml
kind: GarbageCollection
target: Dataset:sergiimk/sensor-temp  # ResourceRef to the dataset to collect garbage from
```

`Verify` - checks dataset metadata for integrity, optionally replaying transformations.

```yaml
kind: Verify
target: Dataset:sergiimk/sensor-temp  # optional: defaults to the flow-level target
replayTransform: true  # optional: re-executes transformations to verify reproducibility
```

`WebhookCall` - dispatches a payload to a `WebhookEndpoint` resource.

```yaml
kind: WebhookCall
endpoint: WebhookEndpoint:sergiimk/notify-slack  # ResourceRef to the WebhookEndpoint
payload: '{"event": "ingest-complete", "dataset": "{{task.source}}"}'  # optional, supports templating
retryPolicy:                     # optional: overrides the flow-level retry policy for this task
  maxAttempts: 5
  minDelay: 30s
  backoff: Exponential
```

Custom task types can also be specified using a full schema URI as the kind:

```yaml
kind: https://acme.com/schemas/tasks/v1/SomeTask
someCustomParam: value
```


### `FlowRun`
`FlowRun` resources are a set of tasks to be executed in a sequence.

Example:
```yaml
$schema: https://opendatafabric.org/schemas/flows/v1alpha1/FlowRun
headers:
  id: c27331ce-ce88-4ff9-8c5a-4ce8107cc03f
  name: flow-run-c27331ce-ce88-4ff9-8c5a-4ce8107cc03f
  ownerReferences:
    - Flow:f47ac10b-58cc-4372-a567-0e02b2c3d479  # ResourceRef of the Flow that spawned this run
spec:
  target: Dataset:sergiimk/foo
  tasks:
    - kind: Transform   # Implicit name: task-0-transform
    - kind: GarbageCollection  # Implicit name: task-1-garbage-collect
status:
  phase: Ready  # NOTE: FlowRun resource is deleted when the run finishes, like a Task
  conditions:
    # Tracks the overall status and the tasks that were spawned during the execution
    https://opendatafabric.org/schemas/flows/v1alpha1/FlowRunStatus:
      status: Running  # Waiting / Running / Finished
      tasks:
        - name: task-0-transform  # Corresponds to spec.tasks[0]
          task: Task:a1b2c3d4-1111-2222-3333-444444444444  # ResourceHandle
          status: Finished
          outcome:
            kind: Success
          lastUpdatedAt: 2026-09-11T02:00:00Z
        - name: task-1-garbage-collect   # Corresponds to spec.tasks[1]
          task: Task:e5f6a7b8-5555-6666-7777-888888888888  # ResourceHandle
          status: Finished
          outcome:
            kind: Success
          lastUpdatedAt: 2026-09-11T02:02:00Z
    # Explains what led to execution of this flow
    # In case of a retry - the causes of the original run are preserved
    https://opendatafabric.org/schemas/flows/v1alpha1/FlowRunActivationCauses:
      activationCauses:
        - activationTime: 2026-09-11T02:00:00Z
          initiator: system  # AccountHandle
          trigger:  # Copy of the trigger's configuration in the parent Flow
            kind: Manual
      lateActivationCauses: []
    # Links to the previous FlowRun, if this is a retry
    https://opendatafabric.org/schemas/flows/v1alpha1/FlowRunRetry:
      retryOf: FlowRun:9b2e4f1a-3c7d-4e8b-a1f2-6d5e7c8b9a0d  # ResourceHandle
      retryNumber: 2  # Second time retrying (i.e. third run total)
```

The `spec.target` on the `FlowRun` level is used as the default `target` for tasks in `spec.tasks` list to avoid duplication.

Like tasks, `FlowRun` resources are **deleted as soon as the run finishes** and stay readable for the retention period. Deleting a run that has not finished yet cancels it, together with its unfinished tasks, which reference the run in `ownerReferences`.

A run created by the flow controller copies the `serviceAccount` of its `Flow` into its own spec, so changes to the flow affect only future runs, never runs in progress.

> Note: Although `retryOf` and `activationCauses` are immutable and known at `FlowRun` creation, they are part of `status` rather than `spec` because they carry information that can only be reliably set by the controller, not by a user.


### `Flow`
`Flow` resources act as templates for instantiating `FlowRun`s and define triggers that decide when to instantiate them.

Example:
```yaml
$schema: https://opendatafabric.org/schemas/flows/v1alpha1/Flow
headers:
  name: compact-and-gc-roots
spec:
  target:  # Selector matching all Root datasets under `sergiimk`
    type: Dataset
    account: sergiimk
    name: %
    labels:
      datasetKind: Root
  triggers:
    - kind: Event
      events:
        type: dataset.ref.updated  # TODO: Spec for event types / groups
      cooldown: 10min
  tasks:
    - kind: Compaction
      maxSliceSize: 100MiB
      maxSliceRecords: 10000
      onNoOp: Break         # Break / Continue: Break finishes the flow run early without error
      onFailure: Fail       # Fail / Continue
    - kind: GarbageCollection
  retryPolicy:
    maxAttempts: 3
    minDelay: 1min
    backoff: Exponential    # optional: Linear / Exponential, constant delay when omitted
  recentBindingsRetention:  # Controls retention for `FlowStatus.recentBindings`
    maxBindings: 10
  recentRunsRetention:      # Controls retention for `FlowStatus.recentRuns`
    maxRuns: 100            # Also capped by the controller settings
    maxAge: 30d
status:
  phase: Ready
  conditions:
    https://opendatafabric.org/schemas/flows/v1alpha1/FlowStatus:
      status: Active  # Active / Paused
      recentBindings:
        - target: Dataset:sergiimk/foo
          boundAt: 2026-01-01T00:00:00Z
      bindingsTotal: 1
      recentRuns:
        - flowRun: FlowRun:f47ac10b-1111-2222-3333-444444444444  # ResourceHandle
          status: Finished
          outcome: Success
          finishedAt: 2026-09-11T02:00:00Z
          retryOf: FlowRun:9b2e4f1a-5555-6666-7777-888888888888  # ResourceHandle
          retryNumber: 1  # First time retrying (i.e. second run total)
        - flowRun: FlowRun:9b2e4f1a-5555-6666-7777-888888888888  # ResourceHandle
          status: Finished
          outcome: Failed
          finishedAt: 2026-09-10T02:00:00Z
```

The `spec.target` on the `Flow` level is used as the default `target` for triggers in `spec.triggers` list and tasks in `spec.tasks` list to avoid duplication while still allowing overrides (e.g. triggering a flow on dataset `A` based on events in dataset `B`).


#### Target Selector
When a `Flow`'s `target` selector matches a resource, the flow controller sets up triggers for that resource automatically. As resources are created or deleted, the controller subscribes to those events and updates its set of active targets accordingly.

The association between a `Flow` and its matched resources is purely a derived state that the controller maintains. The `FlowStatus.recentBindigs` may reflect last N bindings that were created for debugging purposes. To show the full paginated list of bindings, the flow controller may provide a dedicated API for querying the index, e.g. in REST:
- `GET /flow/v1alpha1/flow/_/inverseSearch?target={ResourceRef}` - list flows by target
- `GET /flow/v1alpha1/flow/{id}/targets` - list targets by flow


### `FlowTrigger`
Flows specify a set of triggers that decide when to instantiate a `FlowRun`.

`FlowRun` stores the trigger configuration that lead to its creation in `activationCauses`.

**Core trigger types**:

`Manual` trigger - reacts to an API call or a UI button press.

```yaml
kind: Manual
```

`Schedule` trigger - fires on specified Cron schedule. Guaranteed to fire if node was down when the next tick was supposed to happen. Fires only once for all missed ticks.

```yaml
kind: Schedule
cron: "@daily"
```

`Interval` trigger - fires at regular intervals. Guaranteed to fire if node was down when the next tick was supposed to happen. Fires only once for all missed ticks.

```yaml
kind: Interval
interval: 15m
```

`Event` trigger - reacts to events on the event bus. This is a very low-level trigger that should be used sparingly.

```yaml
kind: Event
target: Dataset:sergiimk/foo
events:
  type: dataset.ref.updated  # Domain event filter (TODO: Spec for event types)
```

`InputsUpdated` trigger - fires when inputs of a derivative dataset have updates.

```yaml
kind: InputsUpdated
target: Dataset:sergiimk/bar
minRecordsToAwait: 100  # optional batching
maxAwaitInterval: 1h  # run at least once an hour if minRecordsToAwait have not been reached
```

`Source` trigger - fires when the specified source receives new data.

```yaml
kind: Source
source: Source:sensor.temp.http
minRecordsToAwait: 100  # optional batching
maxAwaitInterval: 1h  # run at least once an hour if minRecordsToAwait have not been reached
```

Besides triggers defined in ODF spec custom triggers can also be specified.

```yaml
kind: https://acme.com/schemas/tasks/v1/SpecialTrigger
someCustomParam: value
```

The following properties are common across all trigger types:

```yaml
enabled: true  # Allows to pause an individual trigger
cooldown: 10m  # Don't fire more often than every 10 minutes (batches multiple activations into one)
cooldownMaxBatch: 100  # Fire without waiting for the cooldown to end after this many activations
```


### Authorization
Authorization of tasks and flows involves three parties:
- **Subject** - the principal creating or updating a task or a flow, i.e. making the API call
- **Owner** - the account the task or flow is placed under (`headers.account`)
- **Principal** - the identity a task executes as: the `serviceAccount` if specified, otherwise the owner

Since organizations can't act as principals, tasks and flows placed under an organization must specify a `serviceAccount`. A `FlowRun` inherits the owner and the `serviceAccount` of its `Flow`, and a task created from a `FlowRun` inherits them from the run.

Example:
```yaml
$schema: https://opendatafabric.org/schemas/flows/v1alpha1/Flow
headers:
  account: acme
  name: ingest-sensors
spec:
  serviceAccount: acme/ingest-bot  # AccountRef to an account of service account type
  target: Dataset:acme/sensor-temp
  # ...
```

The executor of every task type provides a step that returns the **authorization actions** - the actions a task performs and their objects - based on its spec and the current state of the resources it references. For example, `Transform` returns `Write` on the target dataset and `Read` on each of its inputs, and `Ingest` returns `Write` on the target dataset and `Read` on its `Source`. Required actions can't be expressed in the schema of a task type, as they depend on the state of other resources (e.g. the inputs defined in the metadata of the target).

Authorization happens in two stages:
- **Admission** - when a `Task`, `FlowRun`, or `Flow` resource is created or updated, its controller resolves the required actions and checks that they are permitted for:
  - the `serviceAccount`, if specified - the subject only needs the [`ActAs`](./020-auth.md#actas-action) action on it
  - otherwise both the owner and the subject - the subject can't place work under another account to do what they can't do themselves

  Creating a task or a flow under another account additionally requires the `Create` action on its type with that account as `targetOwner`, which represents the consent of the account to own and pay for it. Since the subject is checked regardless of placement, placing work under another account only affects ownership (the resource stays when its creator departs) and billing, never the permissions the work has. Using a `serviceAccount` is the only way for the subject to exceed their personal permissions, by delegation - e.g. when an organization allows modifying production datasets only via automation and not manually.

- **Execution** - the executor restricts the permissions of the principal to the required actions recorded at admission, similar to access token scopes in [RFC-020](./020-auth.md). The required actions are used as-is and never resolved again, so a step outside of them is denied even if the state of resources has changed since admission (e.g. an input was added to a derivative dataset). Every step a worker performs (e.g. reading inputs, decrypting secrets, writing data, calling webhooks) is authorized against the restricted principal at the time the step is performed. The permissions of the principal are never captured at admission, so revoking a permission of the principal affects tasks that are already queued or running, and a task can never do more than it requires and its principal is allowed to do at the time of execution. A step that is denied fails the task.

A task records its required actions in its status at admission. This guarantees that they always reflect what was authorized, and allows tracing a denied step to what changed since admission:
```yaml
https://opendatafabric.org/schemas/tasks/v1alpha1/TaskAuthActions:
  actions:
    - action: https://opendatafabric.org/schemas/datasets/v1alpha1/actions/Write
      object: Dataset:sergiimk/foo
    - action: https://opendatafabric.org/schemas/datasets/v1alpha1/actions/Read
      object: Dataset:sergiimk/bar
```

The required actions of a flow are those of its tasks for all of its current targets. They are checked at admission of the flow but not recorded, as every `FlowRun` and task spawned by the flow is admitted on its own against the principal of the flow, and each task records its own required actions. As long as the targets of a flow are fixed, placing it under another account therefore can't escalate the permissions of its creator. A `Flow` with a target selector, however, also matches resources that don't exist at admission and so can't be checked for the subject - such a flow must either specify a `serviceAccount` or be created by its owner.

Since tasks of a flow resolve their required actions at their own admission, a flow picks up new dependencies of its targets (e.g. an input added to a derivative dataset) without its creator being checked for them. Adding dependencies to a dataset is therefore authorized when it happens, as defined in [RFC-020](./020-auth.md#actions).

Scenarios of collaboration on resources of other users and organizations are listed in [Appendix B](#appendix-b-collaboration-scenarios), and the alternative designs that were evaluated against them are described in [Appendix C](#appendix-c-placement-and-principal-options).


## Appendix A: Flow System Prototype in Kamu
The design is roughly captured by the following GQL types:
```rust
type Task {
	taskId: TaskID!
	status: TaskStatus!
	cancellationRequested: Boolean!
	outcome: TaskOutcome
	createdAt: DateTime!
	ranAt: DateTime
	cancellationRequestedAt: DateTime
	finishedAt: DateTime
}
enum TaskStatus {
	QUEUED
	RUNNING
	FINISHED
}
union TaskOutcome = TaskOutcomeSuccess | TaskOutcomeFailed | TaskOutcomeCancelled
union TaskFailureReason = TaskFailureReasonGeneral | TaskFailureReasonInputDatasetCompacted | TaskFailureReasonWebhookDeliveryProblem

// When to run the flow
type FlowTrigger {
	paused: Boolean!
	schedule: FlowTriggerScheduleRule
	reactive: FlowTriggerReactiveRule
	stopPolicy: FlowTriggerStopPolicy!
}
union FlowTriggerScheduleRule = TimeDelta | Cron5ComponentExpression
type FlowTriggerReactiveRule {
	forNewData: FlowTriggerBatchingRule!
	forBreakingChange: FlowTriggerBreakingChangeRule!
}

// NEW: Flow
type FlowConfiguration {
	rule: FlowConfigRule!
	retryPolicy: FlowRetryPolicy
}

// Parameters used to plan the task
// NEW: Flow.spec.tasks[].params
type FlowConfigRule = FlowConfigRuleIngest | FlowConfigRuleCompaction | FlowConfigRuleReset
type FlowConfigRuleCompaction {
	maxSliceSize: Int!
	maxSliceRecords: Int!
}
type FlowConfigRuleIngest {
	fetchUncacheable: Boolean!
	fetchNextIteration: Boolean!
}
type FlowConfigRuleReset {
	mode: FlowConfigResetPropagationMode!
	oldHeadHash: Multihash
}

// Whether to retry on failures
// NOTE: Old flows could only execute one thing
// NEW: Flow.spec.retryPolicy
type FlowRetryPolicy {
	maxAttempts: Int!
	minDelay: TimeDelta!
	backoffType: FlowRetryBackoffType!
}

// A single execution (run) of the flow
// NEW: FlowRun
type Flow {
  flowId: FlowID!
  datasetId: DatasetID
  description: FlowDescription!
  status: FlowStatus!
  outcome: FlowOutcome
  timing: FlowTimingRecords!
  taskIds: [TaskID!]!
  history: [FlowEvent!]!
  initiator: Account
  primaryActivationCause: FlowActivationCause!
  startCondition: FlowStartCondition
  configSnapshot: FlowConfigRule
  retryPolicy: FlowRetryPolicy
  relatedTrigger: FlowTrigger
}

enum FlowStatus {
	WAITING
	RUNNING
	RETRYING
	FINISHED
}

// What led to the execution of the flow
// NEW: Flow.spec.triggers
type FlowStartCondition = FlowStartConditionSchedule | 
                          FlowStartConditionThrottling | 
                          FlowStartConditionReactive | 
                          FlowStartConditionExecutor

union FlowActivationCause = FlowActivationCauseManual | 
                            FlowActivationCauseAutoPolling | 
                            FlowActivationCauseDatasetUpdate | 
                            FlowActivationCauseIterationFinished

type DatasetFlowProcess {
	flowType: DatasetFlowType!
	dataset: Dataset!
	summary: FlowProcessSummary!
}

// Summary of last flow runs (for UI cards)
type FlowProcessSummary {
	effectiveState: FlowProcessEffectiveState!
	consecutiveFailures: Int!
	stopPolicy: FlowTriggerStopPolicy!
	lastSuccessAt: DateTime
	lastAttemptAt: DateTime
	lastFailureAt: DateTime
	nextPlannedAt: DateTime
	runningSince: DateTime
	pausedAt: DateTime
	autoStoppedReason: FlowProcessAutoStopReason
	autoStoppedAt: DateTime
}
```


## Appendix B: Collaboration Scenarios
This appendix lists scenarios of creating tasks and flows that involve resources of other users and organizations. They were used to evaluate the options in [Appendix C](#appendix-c-placement-and-principal-options) that led to the design described in [Authorization](#authorization), along the following questions:
- **Principal** - whether a task executes as the principal that created it or as the account it is placed under (`headers.account`), unless overridden by `serviceAccount`
- **Placement** - which account a task or flow is placed under, which determines who sees it in default listings and who can manage it
- **Billing** - who is billed for the work: the account the resource is placed under, the owner of the target, or a separate billable entity specified on the resource

Since every step of a task is re-authorized against its principal during execution, scenarios where a task merely needs permissions on resources of several accounts (e.g. reading inputs from datasets of other users, decrypting secrets of another account, calling a webhook, or overriding the flow-level target) are not listed: such task succeeds if its principal holds the permissions at the time of execution and fails otherwise.


### Own Resources
- **A1. Baseline** - `alice` runs a task on `Dataset:alice/foo`, placed under `alice`, without a `serviceAccount`. Creator, placement, principal, and billed account all coincide.
- **A2. Reduced permissions** - `alice` runs a task on her own dataset as `ServiceAccount:alice/ingest-bot` to limit what it can do. As the owner, she is implicitly allowed to use service accounts under her account.


### Resources of Another User
- **B1. One-off task by a collaborator** - `bob` holds `Write` on `Dataset:alice/foo` and runs a one-off `Transform`. Who pays for this run - `bob`, who initiated it, or `alice`, who owns the dataset? The task could be:
  - placed under `bob` and executed as `bob` - the task fails if `alice` revokes his permissions while it is queued, but `alice` doesn't see the task in her default listing
  - placed under `alice` and executed as `alice` - `alice` sees the task, but `bob` doesn't see the task he just created in his default listing
- **B2. Task placed under another account** - `bob` creates a task with `headers.account: alice`. If the principal is the placement account, creating a task under an account amounts to impersonating it. What does a permission to create a `Task` under `alice` grant, and what must admission check beyond it? Otherwise `bob` could:
  - `SyncTo` the private `Dataset:alice/foo` into a bucket he controls
  - `Reset` `Dataset:alice/foo` while holding `Write` but not `AlterHistory`
  - use `SecretSet`s and `WebhookEndpoint`s of `alice` with destinations of his choosing
- **B3. Public dataset without grants** - `bob` has no grants on `Dataset:alice/foo`, but it allows public reads:
  - `Verify` only needs `Read`, so it can be placed under and executed as `bob`
  - refreshing a public derivative dataset writes into the dataset of `alice`. Does it require `Write`, or is a weaker action sufficient, since the transformation is defined by the dataset and its result is verifiable? Who is billed for it?
- **B4. Triggering another user's flow** - `bob` is allowed to manually trigger `Flow:alice/bar` but has no permissions on the data. The `FlowRun` is placed under `alice` and `bob` is recorded in `activationCauses`. This is safe as long as `alice` controls the flow spec, but would let `bob` steer the principal of `alice` if manual triggers ever accept parameters (e.g. the block to reset to or the URL to ingest from).
- **B5. Editing another user's flow** - `bob` can edit `Dataset:alice/foo` and creates or edits a `Flow` under `alice`. This schedules arbitrary future work executed as `alice` indefinitely, similar to a GitHub collaborator editing a workflow that has access to repository secrets. Does a permission on a dataset imply a permission to create flows under its owner's account, or should `Create` of the `Flow` type under `alice` be granted separately?
- **B6. Own flow targeting another user's dataset** - `bob` creates a `Flow` under his own account targeting `Dataset:alice/foo` (e.g. a scheduled transform). It executes as `bob` and stops working when he loses permissions, while performing work on the dataset of `alice` that she doesn't see in her default listing.
- **B7. Revocation after flow setup** - `alice` grants `bob` permissions to set up flows on her dataset, then revokes them. Should the flows keep running? The answer follows from whether they are placed under `alice` or `bob`.
- **B8. Cancelling a collaborator's work** - `alice` wants to cancel a runaway task or delete a misconfigured flow that `bob` created for her dataset. If it is placed under `bob` and executes as him, `alice` doesn't need permissions on his resources - she can revoke his permissions on her dataset instead, which makes his tasks in flight fail and stops his flows during execution. Since a task normally finishes soon after it is created, cancelling it directly is rarely practical anyway.
- **B9. Viewing task history** - `carol` can read `Dataset:alice/foo` and wants to see which tasks ran on it. Is `View` of a `Task` derived from `View` of its target or from its placement? How does listing tasks by account differ from listing them by target?


### Resources of an Organization
- **C1. One-off task by a member** - `bob` holds `Write` on `Dataset:acme/foo` via a team group and runs a one-off task:
  - placed under `bob` - `bob` may be billed instead of `acme`
  - placed under `acme` - a `serviceAccount` is required since organizations can't act. This is heavy when `bob` already holds the permissions, and loses the fact that `bob` ran the task unless provenance is captured separately.
- **C2. Organization admin** - `bob` is a member of `Group:acme/admins` and has owner rights over `acme` resources. Can he place a task under `acme` that executes as himself rather than as a service account?
- **C3. Using a service account** - `bob` creates a `Flow` under `acme` with `serviceAccount: ServiceAccount:acme/ingest-bot`. Admission requires `bob` to hold the [`ActAs`](./020-auth.md#actas-action) action on the service account, which `acme` admins hold implicitly and can grant to others. Being able to create flows under `acme` alone doesn't give `bob` the permissions of its service accounts.
- **C4. Leaving the organization** - `bob` leaves `acme`:
  - flows under `acme` that use a service account keep running, similar to repositories staying with a GitHub organization
  - tasks and flows under the own account of `bob` that target `acme` datasets fail during execution
- **C5. Plain membership** - `bob` is in `Group:acme/members` without any policy bindings. Triggering `acme` flows and viewing `acme` tasks are permissions that are checked like any other, so whether `bob` can do either depends only on the permissions he was granted, not on the membership itself.
- **C6. Selector flows** - `bob` creates a `Flow` under `acme` with `serviceAccount: ServiceAccount:acme/ingest-bot` and a selector matching all `acme` datasets, while the service account holds `Write` on only some of them. Targets are bound later as datasets are created. Re-authorization during execution makes this safe, but tasks on targets the service account can't act on would fail on every activation. Should the selector be bounded by permissions of the principal at admission, at binding time, or not at all? The same applies to a flow under `alice` whose selector matches datasets of other accounts.


### Flow-spawned and System Tasks
- **D1. Tasks created by the flow controller** - tasks of a `FlowRun` are created by the node, so their principal can't be their creator and is instead inherited from the run. For a flow placed under a user account without a `serviceAccount`, the creator rule would make its tasks execute as whoever created or last edited the `Flow`, who may not be the flow's owner (see B5).
- **D2. Retries after changes** - a failed `FlowRun` is retried after the `serviceAccount` of its flow was changed. Does the retry use the `serviceAccount` of the original run or the one of the current flow spec?
- **D3. Node maintenance** - node admins set up maintenance flows (e.g. `GarbageCollection`) placed under `node` that target datasets of all accounts. Under which principal do their tasks execute: the `Node` itself, which can do anything, the node admin who created the flow, or a service account under `node` granted only the actions maintenance needs?


## Appendix C: Placement and Principal Options
This appendix explores the options of placing tasks and flows and choosing their principal, and evaluates them against the scenarios in [Appendix B](#appendix-b-collaboration-scenarios). Option E was chosen and is described in [Authorization](#authorization). In all options, every step of a task is re-authorized against its principal during execution.

The following scenarios don't depend on the choice and are left out of the comparison:
- A1, A2, C5, and D2 work the same way in all options
- B9 - listing tasks by target requires `View` of a `Task` to be derived from `View` of its target in all options, since `carol` is neither the creator nor the owner
- Billing - can be decoupled from placement by a separate billable entity specified on the resource, so billing outcomes below are noted only as defaults


### Option A: Always Target Owner
- **Placement** - tasks and flows are always placed under the account that owns their target
- **Principal** - the placement account, or `serviceAccount`, which is required for organizations
- **Admission** - since the task executes as the owner, the creator must hold every permission the task needs on its target (e.g. `Write` for `Transform`, `AlterHistory` for `Reset`, `Decrypt` on referenced secrets), so the executor of every task type, including custom ones, has to resolve the permissions a task requires

Strengths:
- Work on a dataset is always owned, visible, and manageable by the dataset owner (B1, B8), similar to how the prototype in Kamu attaches flows to datasets
- Flows keep running after their creator loses permissions or leaves an organization (B7, C4)

Weaknesses:
- Admission authorizes the creator against the resolved permissions of a task, while execution authorizes the owner. A missing or incorrect resolution lets the creator act as the owner (B2, B5), and revoking the creator's permissions doesn't affect already queued tasks.
- No personal automation on datasets of others (B6), and the owner is billed by default for work requested by others, including anyone verifying a public dataset (B3)
- Every task placed under an organization requires a service account, including one-off tasks by members who already hold the permissions (C1, C2)
- Flows can't target resources of other accounts, as their tasks would be placed under and executed as another account (D1), and node maintenance flows need an exception to place tasks under `node` (D3)
- A flow with a selector matches resources that don't exist at admission, so the creator can't be checked for them. Unless such a flow specifies a service account or is created by the owner, its tasks on new resources would execute as the owner without any check of the creator (C6).


### Option B: Always Creator
- **Placement** - tasks and flows are always placed under the account of the principal that creates them, while resources spawned by controllers (`FlowRun`s and their tasks) are placed under the account of their flow
- **Principal** - the placement account, i.e. the creator, or a `serviceAccount` under it

Strengths:
- A task can never do more than its creator (B2), and revoking permissions takes effect immediately
- Personal automation on datasets of others, with the creator billed by default (B3, B6)

Weaknesses:
- Nobody can set up automation for another account (B5), and flows stop working when their creator loses permissions (B7) or leaves an organization (C4)
- Organizations can't own flows, so all automation belongs to individual members (C3, C6), and node maintenance flows belong to individual node admins (D3)
- Work of members on organization resources is billed to members by default (C1)


### Option C: Always Target Owner, with Creator as Principal
- **Placement** - tasks and flows are always placed under the account that owns their target, as in Option A
- **Principal** - the creator, or `serviceAccount`. Tasks spawned by flows execute as the creator of their flow.

Strengths:
- Work on a dataset is owned, visible, and manageable by the dataset owner (B1, B8), while a task can never do more than its creator (B2)
- One-off tasks of organization members need no service account (C1, C2)

Weaknesses:
- Each resource carries three identities (owner, creator, and `serviceAccount`), making it hard to tell with whose permissions the work is performed
- Flows owned by the target owner execute as their creator, so they stop working when the creator loses permissions (B5, B7) or leaves an organization unless a service account is used (C4), and their behavior depends on who created or last edited them (D1)
- Manual triggers either execute as the initiator, requiring data permissions from anyone who triggers a flow, or as the creator of the flow (B4)
- No personal automation on datasets of others (B6), the owner is billed by default for work requested by others (B3), and node maintenance executes as the node admin who set it up (D3)


### Option D: Creator Picks Placement, Owner as Principal
- **Placement** - chosen by the creator in `headers.account`, defaulting to the creator's own account. Creating a `Task` or a `Flow` under another account requires the `Create` action on that type with that account as `targetOwner`, which is implied for own account and for organization admins. Resources spawned by controllers are placed under the account of their flow.
- **Principal** - the placement account, or `serviceAccount`, which is required for organizations

Strengths:
- Supports both personal automation (B3, B6) and automation held by the owner (B5, C3, C6, D3), with a single rule for the principal: the account the resource is placed under, or its service account
- Whether work survives the creator losing permissions is decided explicitly by its placement (B7, C4)

Weaknesses:
- Permission to create tasks or flows under another account amounts to letting the creator act as that account (B2, B5), including on resources that a selector of a flow matches in the future (C6). It is granted per account, unless an engine-specific policy narrows it using the target, or admission additionally checks the creator against the resolved permissions of a task as in Option A. Such a grant is likely too dangerous to ever be allowed on a real node - proposing tasks that require manual approval of the owner could be a safer future mechanism.
- One-off tasks placed under an organization require a service account (C1, C2)


### Option E: Creator Picks Placement, Admission Check, Scoped Execution
The previous options let a task or a flow use all permissions of its principal, while its creator may be authorized only for some resources. For example, `bob` allowed to set up flows for `Dataset:alice/foo` could create a flow under `alice` that targets `Dataset:alice/bar`. This option checks the creator at admission and restricts the principal during execution, similar to how `GITHUB_TOKEN` of a GitHub workflow is scoped to a single repository regardless of the permissions of the workflow's author.

This is the design described in [Authorization](#authorization):
- The executor of every task type returns the required actions of a task - the actions it performs and their objects
- At admission, the required actions are checked for the `serviceAccount` if specified, in which case the subject only needs `ActAs` on it, and otherwise for both the owner and the subject
- The required actions of a task are recorded in its status at admission, and during execution the principal - the `serviceAccount` or the owner - is restricted to them as-is

Strengths:
- Tasks perform only the actions they require, not everything their principal is allowed to do. Unlike in Option A, an action that an executor fails to return is denied during execution rather than performed with the permissions of the owner.
- A `serviceAccount` is the only way for the subject to exceed their personal permissions, by delegation. This is useful e.g. when an organization allows modifying production datasets only via automation and not manually. In organizations, `ActAs` on service accounts defines what kind of automation a member can create (C3).
- Placing tasks and flows under another account only affects ownership (the resource stays when its creator departs) and billing (B7, C4)
- When `bob` maintains `Dataset:alice/foo`, he can create flows under `alice` that touch `alice/foo`, but not `alice/bar` (B2, B5)
- Flows can touch multiple targets, and service accounts and `Node` can hold broad permissions without every flow being able to use all of them (C6, D3)

Weaknesses:
- The executor of every task type, including custom ones, has to implement returning its required actions
- Flows pick up changes in dependencies of their targets (e.g. an input added to a derivative dataset) without their creator being checked for them, which relies on dependencies of datasets being authorized when they are introduced. This is needed regardless of the option: otherwise `bob` holding `Write` on derivative `Dataset:alice/foo` could add `Dataset:alice/bar` as its input and read its data through `foo` once a flow of `alice` executes the transformation.
- Placing a resource under another account makes that account own and pay for it, which requires its consent via the `Create` action. Alternatively, ownership could be transferred to an account that accepts it, by means outside of this RFC.
- A flow with a target selector can't be checked for the subject on resources that don't exist yet, so unless it specifies a `serviceAccount` it must be created by its owner (C6)
- One-off tasks placed under an organization require a service account, as in Option D (C1, C2). If billing is decoupled from placement by a separate billable entity, a member could instead place a one-off task under their own account, executing as themselves, and bill the organization.
- Requires the authorization engine to support restricting a principal to a set of actions, similar to access token scopes in [RFC-020](./020-auth.md)


### Comparison
✅ - works, ⚠️ - works with an extension or a caveat, ❌ - not supported or breaks the expected behavior.

| Scenario | A | B | C | D | E |
|---|---|---|---|---|---|
| B1. One-off task by a collaborator | ✅ | ✅ | ✅ | ✅ | ✅ |
| B2. Task placed under another account | ⚠️ | ✅ | ✅ | ⚠️ | ✅ |
| B3. Public dataset without grants | ⚠️ | ✅ | ⚠️ | ✅ | ✅ |
| B4. Triggering another user's flow | ✅ | ✅ | ⚠️ | ✅ | ✅ |
| B5. Editing another user's flow | ⚠️ | ❌ | ❌ | ⚠️ | ✅ |
| B6. Own flow targeting another user's dataset | ❌ | ✅ | ❌ | ✅ | ✅ |
| B7. Revocation after flow setup | ✅ | ❌ | ❌ | ✅ | ✅ |
| B8. Cancelling a collaborator's work | ✅ | ✅ | ✅ | ✅ | ✅ |
| C1. One-off task by a member | ⚠️ | ⚠️ | ✅ | ⚠️ | ⚠️ |
| C2. Organization admin | ⚠️ | ✅ | ✅ | ⚠️ | ⚠️ |
| C3. Using a service account | ✅ | ❌ | ✅ | ✅ | ✅ |
| C4. Leaving the organization | ✅ | ❌ | ⚠️ | ✅ | ✅ |
| C6. Selector flows | ⚠️ | ❌ | ✅ | ⚠️ | ⚠️ |
| D1. Tasks created by the flow controller | ⚠️ | ✅ | ❌ | ✅ | ✅ |
| D3. Node maintenance | ⚠️ | ❌ | ❌ | ✅ | ✅ |

Options that execute work as its creator (B and C) handle one-off tasks well but break long-lived flows, whose work outlives the creator's involvement. Options that execute work as the placement account (A and D) handle flows well, but must treat placing work under another account as a deliberate grant of trust.

Option E was chosen, as it keeps the flexibility of Option D but prevents escalation by checking both the subject and the owner at admission and restricting the principal to the required actions during execution, so placing work under another account only affects ownership and billing. It works in all listed scenarios except C1 and C2, where work placed under an organization requires a service account, which is a separate concern from placement, and C6, where a flow with a selector can be placed under another account only with a service account. Its costs are returning the required actions for every task type and the support for restricting a principal to them in the authorization engine.
