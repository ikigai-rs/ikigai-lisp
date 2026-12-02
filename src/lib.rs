//! `ikigai-lisp` — a Steel-backed Lisp evaluator whose builtins ARE the kernel
//! verbs, cap-scoped.
//!
//! A standalone **ikigai module crate** (like `ikigai-fn` / `ikigai-text`): a host
//! links it in and mounts [`space`], rather than the engine shipping the behavior
//! itself. It depends only on the published `ikigai-core` kernel.
//!
//! One endpoint, [`urn:lisp:eval`](eval), evaluates an s-expression with
//! [Steel](https://github.com/mattwparas/steel). It is the reference for a single
//! idea: **code is a resource, and the capability is the builtin set**. The Lisp
//! program's primitives are the five kernel verbs —
//!
//! - `(source "urn:…" [input])` — SOURCE a resource (optional positional input,
//!   routed to the target's conventional `in` argument);
//! - `(sink "urn:…" content)` — SINK `content` to a resource;
//! - `(meta "urn:…" [type])` — the target's self-description (default `text/turtle`);
//! - `(exists "urn:…")` / `(delete "urn:…")` — the existence and delete verbs.
//!
//! Every one issues a **sub-request back through the host kernel**, carrying the
//! eval's own [`Capability`](ikigai_core::Capability) — never touching the
//! filesystem or network directly. So the same capability that gates *running Lisp
//! at all* (the `urn:cap:lisp` grant this endpoint requires) also attenuates every
//! verb the program can reach: a `(sink …)` the capability doesn't authorize comes
//! back as a typed [`Denied`](ikigai_core::Error::Denied), surfaced to the program
//! as a **catchable Steel error** (`with-handler`), never a panic — and one the
//! program leaves uncaught leaves the eval as that same typed `Denied` (likewise a
//! sub-request's transient `Unavailable`/`Timeout` stays transient), so a caller,
//! a Retry overlay or an agent sees the resource's refusal, not an opaque
//! endpoint string.
//!
//! ## Conformance
//!
//! `tests/conformance.rs` runs `ikigai-conformance` over a fixture kernel binding
//! all three doors — [`eval`], a stored [`program`] and [`run_signed`] — beside the
//! real `ikigai-sign` module the run door verifies through. No door is pure and
//! none is declared cacheable: an eval is live until its program says otherwise
//! (see *Cacheability* below), and the file pins that decision by hand, along with
//! the two things the suite cannot see — a gate inside a sub-resolution, and the
//! declared outputs against the served media types.
//!
//! ## Homoiconic SPARQL — `(sparql-select …)`
//!
//! One builtin goes beyond the raw verbs: `(sparql-select QUERY-SEXPR)` takes a
//! **quoted s-expression** describing a SELECT and runs it. The query is *composed,
//! not string-built* — a Lisp list IS the query AST, so it splices with quasiquote
//! (`` `(select ,vars (where ,@patterns)) ``) and never risks unsanitized
//! interpolation. The query is compiled via the neutral **`ikigai-sexpr`** crate:
//! a thin `steelval_to_sexpr` adapter maps the quoted `SteelVal` onto
//! `ikigai-sexpr`'s language-agnostic [`Sexpr`] datum, then its
//! pure, kernel-free [`sexpr_to_sparql`](ikigai_sexpr::sexpr_to_sparql) turns that
//! into a SPARQL string; the builtin then issues it as an ordinary Source
//! sub-request to `urn:sparql:select` (`query=`) — the SAME cap-scoped, composable
//! path every verb uses. Grammar:
//!
//! ```text
//! (select (?a ?b …) | *          ; projection: a var list, or * for all
//!   (prefix (rdf "http://…") …)   ; optional PREFIX lines
//!   (where (S P O) …)             ; triple patterns; S/P/O = ?var | (iri "…")
//!                                 ;   | pfx:local | "string" | number | a
//!   (order-by ?v (desc ?w) …)     ; optional
//!   (limit N))                    ; optional
//! ```
//!
//! The compiler now lives in `ikigai-sexpr` (a language-agnostic transreptor over
//! a neutral `Sexpr`), so this crate carries only the Steel→`Sexpr` adapter and the
//! verb wiring. An unknown head or malformed term is a clear, catchable error —
//! never a panic (a compile error is mapped at the builtin boundary).
//!
//! ## Reaching every endpoint — `(invoke …)` and `(graph …)`
//!
//! The friendly `(source iri [input])` / `(sink iri content)` wrappers carry the
//! ONE conventional argument each verb usually needs — the 93% case. But many
//! actions take *named* arguments (`key=` for signing, `into=`/`type=` for key
//! generation, `graph=` for a scoped query), and a single positional input can't
//! reach them. `(invoke …)` closes that gap: it is the **general verb**, taking a
//! verb, an IRI, and trailing `"name" value` pairs, so a Lisp program can drive
//! *any* action the substrate offers, not just the single-input ones —
//!
//! ```text
//! (invoke 'source "urn:sign:sign" "in" msg "key" "urn:secret:signing-key")
//! (invoke 'source "urn:secret:generate" "into" "signing-key" "type" "ed25519")
//! ```
//!
//! The verb is carried through unchanged, so a `(invoke 'sink …)` / `(invoke
//! 'delete …)` still forbids caching exactly as the plain wrappers do. Names may be
//! strings or symbols (`'in`), values strings/symbols/integers; an unpaired name or
//! an unknown verb is a catchable error, never a panic.
//!
//! `(graph GRAPH-SEXPR)` is the graph-authoring dual of `(sparql-select …)`: it
//! adapts a quoted `(graph …)` s-expression onto the neutral `Sexpr` and compiles
//! it to canonical RDF **Turtle** with the same pure `ikigai_sexpr::sexpr_to_turtle`
//! the `urn:rdf:from-sexpr` transreptor uses — so the datum is portable between the
//! two. It is a pure transform (nothing to issue): the Turtle string it returns is
//! then `(sink …)`-able, signable, or diffable. Composed, never string-built —
//! ``(graph `(graph ,@triples))`` splices patterns with quasiquote, and a term can
//! never break out to inject syntax.
//!
//! ## The two capability layers
//!
//! 1. **`urn:cap:lisp`** gates "may run arbitrary Lisp at all." It is declared on
//!    the eval action's `requires`, so the kernel enforces it *before dispatch*
//!    (declared = enforced); the endpoint re-checks at entry as a second line, for
//!    the paths with no kernel gate. Either way an eval without it is denied before
//!    a single form is read.
//! 2. **Per-verb enforcement.** Each verb sub-request is checked by the carried
//!    capability through the ordinary kernel machinery — the target endpoint's own
//!    ACL. Slice 1 enforces the capability *on every sub-request*; binding only the
//!    builtins a capability authorizes (the true manifold-under-cap projection) is a
//!    deliberate follow-up, not built here.
//!
//! ## How the synchronous evaluator reaches the async kernel
//!
//! Steel evaluates **synchronously** on its own thread, while the kernel issues
//! sub-requests **asynchronously**. The bridge is the kernel's own
//! [`Invocation::scope_sync`]: the eval runs inside a sync scope holding a
//! blocking [`SyncIssuer`], and every verb builtin calls `issuer.issue(…)` —
//! parking its worker thread, never an executor — while the invocation services
//! each sub-request on the async side. Capability attenuation, cache-dependency
//! recording, and trace parentage are core's guarantees, exactly as if the
//! endpoint had issued the sub-request itself. (This crate was the bridge's
//! first consumer; the private channel plumbing it used to carry moved into
//! core as `scope_sync`.)
//!
//! ## Cacheability (opt-in, NetKernel-style)
//!
//! An eval is **uncacheable by default** — the safe posture, since a program may
//! `sink`/mutate. A program opts THIS eval in with `(cacheable expr)` (permanently
//! cacheable) or `(cacheable/ttl secs expr)` (cacheable for a max-age); both
//! evaluate `expr` and return its value, marking the eval as their side effect.
//! The opt-in is honored only when it is *safe*:
//!
//! - **Mutation wins.** If any `Sink` or `Delete` verb was issued during the run,
//!   the result is forced uncacheable regardless of the opt-in — you cannot cache a
//!   side effect. (The verb contract decides this, not the sink's returned expiry.)
//! - **Never fresher than its inputs.** The kernel already folds every
//!   sub-request's expiry (`most_restrictive`) and golden threads onto the result
//!   after `invoke` returns, so an opted-in `(cacheable (source volatile))` inherits
//!   the source's volatility, and cutting a source's thread invalidates the cached
//!   eval — for free. The module sets only the *author's* ceiling.
//! - **`cacheable/ttl` needs a clock.** The max-age becomes an absolute
//!   `Expiry::At(now + secs)` via the kernel's injected clock; a clockless kernel
//!   declines to cache it (falls back to `Always`), mirroring ikigai-core.
//!
//! The opt-in accumulates as a `CacheHint` (private) in the worker's per-eval state and
//! returns with the result, where the `invoke` side resolves it against the
//! kernel's clock; a program with no `(cacheable …)` form leaves the default
//! `Expiry::Always` untouched.
//!
//! ## Isolation: one engine per evaluation
//!
//! **Nothing one evaluation defines is visible to another** — not a global, not a
//! macro, not a symbol's binding. `urn:lisp:eval` is stateless, and the callers of
//! one worker are unrelated: two peers, two tenants, an unsigned eval and a
//! verified signed program. So every evaluation runs on a Steel engine built for
//! it alone and dropped after it (`tests/isolation.rs`).
//!
//! This used to be a warm template cloned per eval (~0.2 ms), and that isolated
//! VALUES only. Steel's `Engine::clone` shares the compiler between clones — its
//! symbol table, macro scope, `defmacro` kernel and sources — so a `define-syntax`
//! from one eval rewrote the next caller's program under the next caller's
//! capability, a verified signed program included, and a name from an earlier eval
//! read as `#<void>` once the later program grew the global table past its slot
//! (audit round 6, ledger #903). Refusing `define-syntax`/`defmacro` would have kept
//! the clone but not closed the stale-name half, and would have been a list of the
//! forms someone thought of; a fresh compiler closes the class.
//!
//! The cost is one engine build per eval, and the worker pays it AHEAD: it builds
//! the next engine right after answering, while it would otherwise sit idle. Measured
//! with `examples/eval_cost.rs` (release, Apple silicon, `(+ 1 2)`):
//!
//! | traffic                         | warm clone (before) | engine per eval (now) |
//! |---------------------------------|---------------------|-----------------------|
//! | paced (a pause between evals)   | 0.53 ms             | 0.37 ms               |
//! | back-to-back on one worker      | 0.29 ms             | 63 ms                 |
//! | first eval on a new worker      | 87 ms               | 77 ms                 |
//!
//! So ordinary traffic sees no change, and a worker kept continuously busy is
//! bounded by the build: about 60 ms of CPU per eval, ~15 evals per second per
//! worker. (Re-measured after the sandbox: no measurable change; locking an engine
//! down costs about 0.5 ms of its build.) Concurrent callers spread over the pool (up to the worker ceiling), each
//! worker building in parallel.
//!
//! Steel's `Engine` is `!Send` (it holds `Rc`s), so an engine is pinned to the
//! thread that built it: the module keeps a pool of **worker threads** and checks
//! one out per eval, spawning a new one only when all are busy, so nested and
//! concurrent evals never block each other. Verb builtins read the **current
//! eval's issuer from a thread-local** (`CURRENT_EVAL`, private), which the worker
//! sets before each run and clears after. The eval's
//! [`Capability`](ikigai_core::Capability) is never on the worker at all: the
//! issuer resolves every sub-request under the *minting invocation's* capability.
//!
//! ## The sandbox: an allowlist, not Steel's whole stdlib
//!
//! A program holding only `urn:cap:lisp` reaches the world through the kernel verbs and
//! nothing else. Each engine is locked down after its prelude runs: every global not on
//! the allowlist is rebound to a refusal, only the macros programs use stay in scope, and
//! `require`, `require-builtin`, `defmacro`, `begin-for-syntax` and a procedural
//! `define-syntax` are refused before a program compiles. A refusal is a catchable error
//! inside the program and a typed `Denied` when left uncaught. The lists, how the
//! stdlib's part of them was derived, and the tests that pin them are in
//! `src/sandbox.rs` and `docs/design/sandbox-allowlist.md` (audit round 6, ledger #903).
//!
//! ## Stopping a runaway
//!
//! The crate does not time evaluations itself: a host puts a wall-clock governor in
//! front of the space (`ikigai-throttle`'s `Timeout`). When it fires, it drops the
//! eval's future, and that drop INTERRUPTS the program: Steel checks for an interrupt
//! before every instruction it dispatches, the flag stays set, and a `with-handler`
//! handler is instructions too, so a program cannot catch its way past it. The
//! worker is released, so a ceiling's worth of runaways no longer takes `urn:lisp:eval`
//! and `urn:lisp:run` down (`tests/interrupt.rs`). Two things the interrupt does not
//! reach: a native call that runs no instructions (one huge allocation; the bounds are
//! for that), and a verb PARKED on a sub-request, where the governor fires when the
//! endpoint serving that sub-request yields — promptly for one that awaits, only when
//! it returns for one that blocks its thread. Govern a blocking dependency with its
//! own overlay.
//!
//! ## Bounds
//!
//! Steel's reader, expander and compiler recurse once per level of nesting, and a stack
//! overflow aborts the host process rather than failing one eval. So nesting is bounded
//! before Steel sees it — program text, data a program `read`s, and a value passed to
//! `(graph …)` or `(sparql-select …)` — and each worker thread gets an explicit stack
//! sized for the deepest input the bounds admit; program text and `(input)` data are
//! bounded in size too. Each refusal is a typed error (`InvalidArgument` naming the
//! argument at the door, a catchable error inside the program). A host sets the bounds,
//! and the worker ceiling, with [`set_limits`] from its config home or flags; see
//! [`Limits`] for each one, its default, and the measurement behind the stack size.
//! No single call can ask for a huge allocation: the sandbox allows no function that
//! takes a size (`make-vector`, `make-string`), and every allowed one allocates in
//! proportion to what it is given (`tests/bounds.rs`). Growth ACROSS calls — a string
//! doubled in a loop — passes an interrupt check between calls, so a governor bounds it
//! in time; nothing bounds it in size, and a binding with no governor has no memory
//! bound at all.
//!
//! ### `read` keeps a reader per port
//!
//! Steel 0.8.2's `read` keeps its state in ONE reader held by
//! `scheme/modules/reader.scm`. On a string or file port whose text does not close,
//! it returns the port's eof object and leaves the partial form in that reader, so
//! every later `read` appends its port to the stale text and reports `(eof)`. With
//! an engine per eval that can no longer cross an evaluation, but it still crosses
//! reads within one: a reactor draining several tuples per run lost every tuple
//! after a malformed one.
//!
//! The private `PRELUDE_READ` replaces it with a `read` that keeps a reader per port:
//! a port not seen before gets a fresh reader, so no fragment can cross ports, while
//! successive reads of one port still walk its datums in order, interleaved with reads
//! of other ports or not. Input that ends inside
//! a form raises a catchable error naming the cause instead of returning eof. It reads
//! a string port it is handed and nothing else: the sandbox has no default input port
//! (the host's stdin is not a program's) and cannot open a file, so `(read)` alone is a
//! catchable error saying what to do instead. See `tests/read_carryover.rs`.
//!
//! ## Strings are UTF-8: never index-scan one
//!
//! Steel strings are Rust `String`s, so a *character* index costs a walk from the
//! start. `string-ref` is `chars().nth(i)` and `string-length` is `chars().count()`
//! — both O(n) — which makes the ordinary `for i in 0..len` scan **quadratic**, and
//! `(substring s i n)` inside a loop quadratic *and* allocating. Nothing about the
//! code looks slow, which is why this is worth stating rather than leaving to be
//! rediscovered: it was, by a public form field reaching a serial reactor.
//!
//! Measured here (release, Apple silicon), one pass over a string of `n` chars:
//!
//! | n       | `string->list` then walk | `string-ref` per index | `string-length` in the loop test | `substring` per step |
//! |---------|--------------------------|------------------------|----------------------------------|----------------------|
//! | 25 000  | 3.5 ms                   | 15 ms                  | 25 ms                            | 0.28 s               |
//! | 50 000  | 7.2 ms                   | 51 ms                  | 98 ms                            | 1.04 s               |
//! | 100 000 | 11 ms                    | 151 ms                 | 321 ms                           | 4.11 s               |
//!
//! Doubling the input quadruples every column but the first. The rule that follows:
//! **convert once with `string->list` and walk the chars**, hoist `string-length`
//! out of any loop that tests it, and bound the size of untrusted text *before*
//! scanning it — `utf8-length` is the O(1) one (bytes, not chars), so it is the
//! check a hostile input should meet first.

use async_trait::async_trait;
use ikigai_core::{
    space_iri, ArgRef, ArgSpec, Description, Endpoint, EndpointSpace, Error, Exact, Expiry,
    Invocation, Iri, ReprType, Representation, Request, Result, SyncIssuer, Verb,
};
use ikigai_sexpr::Sexpr;
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, Once, OnceLock};
use steel::rerrs::{ErrorKind, SteelErr};
use steel::rvals::SteelVal;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::steel_vm::ThreadStateController;

mod limits;
mod sandbox;

pub use limits::{limits, set_limits, Limits};

/// The capability gating "may run arbitrary Lisp at all." Declared on the eval
/// action's `requires`, so the kernel enforces it before dispatch; the endpoint
/// re-checks at entry as a second line, for the paths where no kernel gate ran.
pub const CAP_LISP: &str = "urn:cap:lisp";

/// The one dialect available in slice 1. `dialect` leaves room for `elisp`/`cl`.
const DIALECT_STEEL: &str = "steel";

/// The XSD `string` datatype IRI — the `class` of the s-expression input.
const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

/// The conventional `text/plain; charset=utf-8` representation type.
fn text_plain_utf8() -> ReprType {
    ReprType::new("text/plain").with_param("charset", "utf-8")
}

/// The same media type as a description-output string.
const TEXT_PLAIN_UTF8: &str = "text/plain;charset=utf-8";

/// The Scheme surface: friendly, variadic verb wrappers over the fixed-arity
/// `%`-prefixed primitives the Rust side registers. Steel's raw variadic-function
/// registration is not public API, so optionality is expressed here, in Scheme,
/// where rest-arguments are trivial (`(source iri)` and `(source iri input)` both
/// work). Run once per engine before the user program.
const PRELUDE: &str = r#"
(define (source iri . rest)
  (if (null? rest) (%source iri) (%source-in iri (car rest))))
(define (sink iri content) (%sink iri content))
(define (meta iri . rest)
  (if (null? rest) (%meta iri) (%meta-as iri (car rest))))
(define (exists iri) (%exists iri))
(define (delete iri) (%delete iri))
(define (cacheable x) (%cache-permanent) x)
(define (cacheable/ttl secs x) (%cache-ttl secs) x)
(define (sparql-select query) (%sparql-select query))
(define (invoke verb iri . pairs) (%verb-args (symbol->string verb) iri pairs))
(define (graph g) (%graph g))
(define (input) (%input))
;; A literal delimiter splitter, using Steel's pure string primitive.
(define string-split split-many)
"#;

/// A `read` that cannot carry one call's leftovers into the next.
///
/// Steel 0.8.2's `read` keeps a SINGLE reader in a module-level global
/// (`scheme/modules/reader.scm`) and, on a string or file port, returns the port's
/// eof object when the accumulated text does not close — WITHOUT clearing that
/// reader. The partial form then sits in the global for the life of the engine:
/// every later `read` appends its port to the stale fragment and reports `(eof)`.
/// One malformed input silently converts every tuple read after it into a parse
/// failure. (Reproduced in `tests/read_carryover.rs`.)
///
/// This replaces it with one that keeps a reader PER PORT, for the life of the
/// evaluation. A port read for the first time is drained into a fresh reader of its
/// own, so no fragment can cross ports; successive reads of one port walk its datums
/// in order, however reads of other ports interleave with them. (The first version
/// kept one port's reader at a time, so reading a second port in between lost the
/// first port's remaining datums — H-F1, audit round 6, ledger #903.) An input that
/// ends inside a form raises a catchable error naming the cause, rather than
/// returning eof and staying broken.
///
/// It reads STRING ports only, and only a port it is handed: the sandbox has no default
/// input port (the host's stdin is not a program's to read — an MCP stdio host carries
/// its protocol there) and no way to open a file, so `(read)` with no port is a
/// catchable error that says what to do instead (see `src/sandbox.rs`).
const PRELUDE_READ: &str = r#"
(require-builtin #%private/steel/reader as %reader.)

;; One (port . reader) pair per port this evaluation has read, so interleaved reads of
;; two ports each keep their place. A reader is #f for a port that held nothing.
(define %readers '())

(define (read . rest)
  (cond
    ((null? rest)
     (error "read: there is no default input port in the sandbox; read from a port, e.g. (read (open-input-string (input)))"))
    ((#%string-input-port? (car rest)) (%read-one-datum (car rest)))
    (else (error "read: only a string port can be read in the sandbox"))))

(define (%read-one-datum port)
  (let ((state (%reader-for port %readers)))
    (if state
        (let ((datum (%reader.reader-read-one state)))
          (cond
            ((not (void? datum)) (%reader.#%intern datum))
            ((%read-tail-is-blank? state) (eof-object))
            (else (error "read: input ends inside a form (unclosed paren or string)"))))
        (eof-object))))

;; The reader already holding `port`'s text, or a new one the first time it is read.
(define (%reader-for port pairs)
  (cond
    ((null? pairs) (%read-drain port))
    ((eq? (car (car pairs)) port) (cdr (car pairs)))
    (else (%reader-for port (cdr pairs)))))

;; Drain `port` into a reader of its own and remember it. #f for a port holding
;; nothing to read, so a blank input is eof rather than a diagnosis about an unclosed
;; form.
(define (%read-drain port)
  (let ((text (trim (read-port-to-string port))))
    (%read-check text)
    (let ((state (if (equal? text "")
                     #f
                     (let ((fresh (%reader.new-reader)))
                       (%reader.reader-push-string fresh text)
                       fresh))))
      (set! %readers (cons (cons port state) %readers))
      state)))

;; Void means the reader could not finish a datum, and two causes look identical from
;; there: the input ran out cleanly (only a comment left) or it ended mid-form. Push a
;; sentinel and read again — a comment contributes nothing, so a clean tail yields the
;; sentinel itself, while an unterminated form swallows it and yields something else.
(define (%read-tail-is-blank? state)
  (%reader.reader-push-string state "\n()")
  (equal? (%reader.reader-read-one state) (list)))
"#;

/// The prelude, in the order each engine runs it.
const PRELUDE_STAGES: [&str; 2] = [PRELUDE, PRELUDE_READ];

/// The `urn:lisp:eval` endpoint: evaluate an s-expression whose builtins are the
/// cap-scoped kernel verbs. See the [module docs](crate).
pub struct LispEval;

/// Construct the [`urn:lisp:eval`](LispEval) endpoint.
pub fn eval() -> LispEval {
    LispEval
}

/// The name [`space`] claims: `urn:iki:space:lisp`.
pub const SPACE_ID: &str = "urn:iki:space:lisp";

/// Mount the module at its conventional IRI (`urn:lisp:eval`). A host links this
/// crate and mounts the returned space; the running principal's
/// [`Capability`](ikigai_core::Capability) then gates both the eval itself and
/// every verb the program reaches.
///
/// The space names itself [`SPACE_ID`]: it is configuration-free, because nothing is
/// read while building it. The [`Limits`] and steel's home are read when an eval
/// runs, not here. Binding another door onto it drops the name (core 0.1.89).
pub fn space() -> EndpointSpace {
    EndpointSpace::new()
        .bind(Exact::new("urn:lisp:eval"), eval())
        .named(space_iri("lisp"))
}

#[async_trait]
impl Endpoint for LispEval {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        // Layer 1 — `urn:cap:lisp`. The kernel has already refused a caller without
        // it, before dispatch and before any cache-serve (core 0.1.49 onward:
        // declared = enforced is the kernel's baseline). This entry check is the
        // second line, for the paths where no kernel gate ran — a detached
        // invocation, a module shim. A typed `Denied` (permanent, never transient).
        source_only(inv, "urn:lisp:eval")?;
        if !inv.capability.allows(CAP_LISP) {
            return Err(Error::Denied(
                format!("urn:lisp:eval requires the {CAP_LISP} capability").into(),
            ));
        }

        // The dialect is fixed to `steel` in slice 1; reject anything else rather
        // than silently evaluating it as Steel.
        let dialect = inv.inline_str("dialect").unwrap_or(DIALECT_STEEL).trim();
        if dialect != DIALECT_STEEL {
            return Err(Error::InvalidArgument {
                name: "dialect".to_string(),
                detail: format!(
                    "unsupported dialect {dialect:?}; only `{DIALECT_STEEL}` is available"
                ),
            });
        }

        let src = read_source(inv)?.to_string();
        // `data=` hands the program a value it reads via `(input)`, kept distinct from
        // `src` — the seam a stored-program endpoint uses to pass a tuple as data, not code.
        let input = optional_str(inv, "data")?.map(|(_, data)| data.to_string());
        let args = Args {
            program: Some("in"),
            data: "data",
        };
        run_eval(inv, src, input, args).await
    }

    fn name(&self) -> &str {
        "eval"
    }

    fn describe(&self) -> Description {
        Description::new("eval")
            .title("Lisp eval")
            .summary(
                "Evaluates an s-expression with the Steel Scheme engine. Its builtins are the \
                 cap-scoped kernel verbs — `(source iri [input])`, `(sink iri content)`, \
                 `(meta iri [type])`, `(exists iri)`, `(delete iri)` — each issued back through \
                 the kernel carrying this eval's capability, so a denied verb surfaces as a \
                 catchable Steel error (`with-handler`), never a panic. `(invoke 'verb iri \
                 \"name\" val …)` reaches any endpoint's named arguments (e.g. `key=`); \
                 `(sparql-select …)` and `(graph …)` compose SPARQL/Turtle homoiconically. \
                 Requires `urn:cap:lisp`; the result is the last form's value as text. \
                 Uncacheable by default; a program opts in with `(cacheable expr)` / \
                 `(cacheable/ttl secs expr)`, honored only when no verb mutated and never \
                 fresher than the eval's own inputs.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_LISP)
            .input(
                ArgSpec::new("in")
                    .summary("the s-expression source to evaluate (piped/positional)")
                    .class(XSD_STRING),
            )
            .input(
                ArgSpec::new("content")
                    .optional()
                    .summary("the s-expression source — the piped-in alternative to `in`")
                    .class(XSD_STRING),
            )
            .input(
                ArgSpec::new("dialect")
                    .summary("the Lisp dialect; only `steel` is available in slice 1")
                    .one_of([DIALECT_STEEL])
                    .default_value(DIALECT_STEEL)
                    .class(XSD_STRING),
            )
            .input(
                ArgSpec::new("data")
                    .optional()
                    .summary(
                        "optional value the program reads via `(input)` (distinct from the source)",
                    )
                    .class(XSD_STRING),
            )
            .output(TEXT_PLAIN_UTF8)
    }
}

/// Run `src` on a warm worker under `inv`'s capability, with `input` reachable from the
/// program via `(input)`. Shared by `urn:lisp:eval` and stored-program endpoints
/// ([`LispProgram`]): the eval runs inside the kernel's [`Invocation::scope_sync`], so
/// every verb builtin's blocking `issuer.issue(…)` carries this invocation's capability
/// and its golden threads fold into the result — core's guarantees, not this crate's.
async fn run_eval(
    inv: &Invocation<'_>,
    src: String,
    input: Option<String>,
    args: Args,
) -> Result<Representation> {
    // The bounds come first: an input out of bounds never reaches Steel, so it cannot
    // overflow a worker's stack, and it never takes a worker at all.
    if let Err(why) = limits::check_program(&src) {
        return Err(match args.program {
            Some(name) => Error::InvalidArgument {
                name: name.to_string(),
                detail: why,
            },
            None => Error::Endpoint(format!("lisp: the stored program is out of bounds: {why}")),
        });
    }
    if let Some(data) = &input {
        let max = limits().max_input_bytes;
        if data.len() > max {
            return Err(Error::InvalidArgument {
                name: args.data.to_string(),
                detail: format!(
                    "the program's data is {} bytes; the bound is {max} (ikigai-lisp \
                     Limits::max_input_bytes)",
                    data.len()
                ),
            });
        }
    }

    // Admit the eval and check out a warm worker FIRST, on the async side. A root at
    // the ceiling is a typed transient refusal (the wire-eval compute governor's
    // bound); an eval nested inside another rides on its root's admission. It must
    // happen before entering the sync scope: the refusal is synchronous and immediate,
    // so a caller probing it with a no-parking poll sees `Unavailable`, never `Pending`.
    let admission = admit(inv)?;
    let worker = checkout_worker()?;

    // If this future is dropped before the program finishes — a fired `Timeout`
    // governor, a caller that gave up — the guard stops the program where it stands,
    // so a runaway releases its worker instead of spinning on it forever (C-B3).
    let job = Arc::new(Mutex::new(JobState::Pending));
    let _stop_on_drop = StopOnDrop(Arc::clone(&job));

    // The sync scope's closure runs on core's scope thread; the Steel engine cannot
    // run THERE (an engine is pinned to the pooled worker thread that built it —
    // `Engine` is `!Send`), so the closure forwards the job — with the scope's
    // [`SyncIssuer`] — to the worker and blocks for the outcome. While the program
    // computes, the scope future is pending (it never blocks its executor thread), so a
    // wall-clock `Timeout` overlay racing this eval can fire. While the program is
    // PARKED on a verb, the scope future is serving that sub-request, and the overlay
    // fires when the endpoint serving it next yields: promptly for an endpoint that
    // awaits, but only when it RETURNS for one that blocks its thread (H-F4, measured
    // at ~480 ms under a 100 ms budget against a 400 ms blocking dependency). Govern a
    // blocking dependency with its own overlay. When the overlay fires, dropping this
    // future interrupts the program (above) and fails the worker's pending
    // `issuer.issue` — a program cannot catch its way past either.
    // The scope is polled with this eval's root ambient, so an eval its sub-requests
    // reach is admitted as nested inside it ([`admit`]).
    let scope = inv.scope_sync(move |issuer| {
        let (result_tx, result_rx) = std::sync::mpsc::sync_channel::<EvalOutcome>(1);
        // A send failure means the pooled worker's thread already exited —
        // surface it exactly like a mid-run death (below), and let it go.
        if worker
            .send(EvalJob {
                src,
                input,
                issuer,
                result_tx,
                job,
            })
            .is_err()
        {
            return (None, EvalOutcome::worker_died());
        }
        // A live worker sends exactly one outcome, then is safe to reuse. A worker
        // that died mid-run drops `result_tx`, so the recv fails — surface it and
        // do not re-pool.
        match result_rx.recv() {
            Ok(outcome) => (Some(worker), outcome),
            Err(_) => (None, EvalOutcome::worker_died()),
        }
    });
    let (worker, outcome) = InRoot {
        root: admission.root(),
        inner: Box::pin(scope),
    }
    .await?;
    // Release the admission before re-pooling, so a root's slot is free by the time
    // its worker is idle again.
    drop(admission);

    // Re-pool a worker that completed cleanly (even when the PROGRAM errored —
    // that is a clean completion; only a dead worker is dropped).
    if let Some(worker) = worker {
        check_in_worker(worker);
    }

    let text = outcome.result?;
    // Resolve the program's cache opt-ins here, where the kernel's clock is
    // reachable, folding multiple opt-ins most-restrictive (in program order).
    let author_expiry = outcome
        .hints
        .into_iter()
        .map(|hint| hint.resolve(inv))
        .reduce(Expiry::most_restrictive);
    let expiry = decide_expiry(outcome.mutated, author_expiry);
    Ok(Representation::new(text_plain_utf8(), text.into_bytes()).with_expiry(expiry))
}

/// Which arguments carried a door's program and its data, for naming a bound's
/// refusal. A stored program arrived with no argument: its refusal is the host's.
struct Args {
    program: Option<&'static str>,
    data: &'static str,
}

/// A stored Lisp program bound as an endpoint — **the program IS the endpoint**. Sourcing
/// it runs the FIXED program (set at bind time) with the invocation's piped input reachable
/// via `(input)`, so a reactor — or any caller — hands it DATA, never code. This is the
/// seam that turns `schedule.scm` into `urn:booking:handle`. Requires `urn:cap:lisp`.
pub struct LispProgram {
    id: String,
    program: String,
}

/// Bind a stored Lisp `program` as an endpoint named `id` (see [`LispProgram`]).
pub fn program(id: impl Into<String>, program: impl Into<String>) -> LispProgram {
    LispProgram {
        id: id.into(),
        program: program.into(),
    }
}

#[async_trait]
impl Endpoint for LispProgram {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        source_only(inv, &self.id)?;
        if !inv.capability.allows(CAP_LISP) {
            return Err(Error::Denied(
                format!("running a Lisp program requires the {CAP_LISP} capability").into(),
            ));
        }
        // The piped tuple/body is the program's DATA (via `(input)`), never its source.
        // `content` is still read, undeclared, for the callers that name it (a reactor,
        // `urn:decide:accept`); see `describe` for why it is not declared.
        let input = first_str(inv, &["in", "content"])?;
        let args = Args {
            program: None,
            data: input.map_or("in", |(name, _)| name),
        };
        let input = input.map(|(_, data)| data.to_string());
        run_eval(inv, self.program.clone(), input, args).await
    }

    fn name(&self) -> &str {
        &self.id
    }

    fn describe(&self) -> Description {
        Description::new(&self.id)
            .title("Lisp program")
            .summary(
                "A stored Lisp program run as an endpoint. The piped input (a reactor's \
                 tuple, a body) is DATA the program reads via `(input)`, never its source; \
                 a caller may also send it as `content`. Requires `urn:cap:lisp`.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_LISP)
            // ONE declared input, so a positional or piped value has exactly one place to
            // go (ledger #980). The engine fills the one declared argument left unnamed, and
            // among several unnamed it keeps only the REQUIRED ones: with `in` and `content`
            // both declared optional, `source <door> x` and `… | <door>` were refused as
            // ambiguous. `in` stays optional (a program that reads no input runs bare), and
            // `content` is still accepted at runtime for the callers that send it by name.
            .input(
                ArgSpec::new("in")
                    .optional()
                    .summary(
                        "the data the program reads via `(input)` (piped/positional; \
                         `content` is accepted too)",
                    )
                    .class(XSD_STRING),
            )
            .output(TEXT_PLAIN_UTF8)
    }
}

/// The s-expression source: the `in` argument, falling back to a piped `content`
/// (pipeline citizenship — a stage piped into `urn:lisp:eval` arrives as `content`).
fn read_source<'a>(inv: &'a Invocation<'_>) -> Result<&'a str> {
    // `in` is the argument the description requires, so it is the one a missing program
    // is named by (H-F3), even though the piped `content` would also have served.
    first_str(inv, &["in", "content"])?
        .map(|(_, src)| src)
        .ok_or_else(|| Error::MissingArgument("in".to_string()))
}

/// An optional inline argument as UTF-8, with its name: `None` when it is absent, and
/// an error when it is present but unusable — not UTF-8, or not inline. Data that
/// cannot be decoded is refused, never quietly replaced by nothing (C-B10).
fn optional_str<'a, 'n>(
    inv: &'a Invocation<'_>,
    name: &'n str,
) -> Result<Option<(&'n str, &'a str)>> {
    match inv.inline_str(name) {
        Ok(value) => Ok(Some((name, value))),
        Err(Error::MissingArgument(_)) => Ok(None),
        Err(other) => Err(other),
    }
}

/// The first of `names` present, as [`optional_str`] reads it.
fn first_str<'a>(
    inv: &'a Invocation<'_>,
    names: &[&'static str],
) -> Result<Option<(&'static str, &'a str)>> {
    for name in names {
        if let Some(found) = optional_str(inv, name)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Every door serves Source only (its description also declares Meta, which the kernel
/// answers from the description without invoking it). An Exists, a Sink or a Delete
/// used to RUN the program — an existence probe executing code, sinks and all (C-B9).
fn source_only(inv: &Invocation<'_>, door: &str) -> Result<()> {
    if inv.request.verb == Verb::Source {
        return Ok(());
    }
    Err(Error::InvalidArgument {
        name: "verb".to_string(),
        detail: format!(
            "`{door}` serves Source (its Meta is its description); {:?} would run the program",
            inv.request.verb
        ),
    })
}

/// The capability to SUBMIT a signed program for execution. Distinct from
/// [`CAP_LISP`] (run arbitrary code): a ceiling can grant `urn:cap:lisp:run`
/// without `urn:cap:lisp`, admitting only programs a trusted key vouches for.
pub const CAP_LISP_RUN: &str = "urn:cap:lisp:run";

/// `urn:lisp:run` — run a **signed** program: the portable-code envelope
/// (wire-eval L1.5). Three independent gates, in order:
///
/// 1. **Origin**: the presented `key` IRI must be in this host's code-signing
///    trust set (fixed at bind time), and the program bytes must verify against
///    the RDF signature-graph via `urn:sign:verify` — issued THROUGH the kernel,
///    so the key resolves as a resource and this module carries no crypto.
///    Transport identity is NOT code provenance: the connection says who is
///    connected, the signature says who authored — a forwarded or store-and-
///    forwarded program (an intray drop has no connection at all) keeps its
///    provenance.
/// 2. **Authority**: the program evaluates under THIS invocation's capability —
///    the signature gates what may RUN, the clamp gates what it may TOUCH.
/// 3. **Compute**: the same worker ceiling and (on served surfaces) Timeout
///    governor as `urn:lisp:eval`.
///
/// The signature covers the PROGRAM (`in`) only. `data` (a piped or positional value
/// lands there, and `content` by name is read the same) is the program's unsigned
/// `(input)` DATA — data is data, never code: the same
/// source/input separation [`LispProgram`] enforces.
///
/// What a host serving this door should know:
///
/// - **A signed program replays.** The signature carries no nonce, expiry or
///   audience, so anyone holding `urn:cap:lisp:run` who has seen a signed program can
///   run it again, here or on any host that trusts the same key, for as long as the key
///   is trusted. Sign programs that are safe to run more than once, or retire the key.
/// - **Its data is unsigned.** Whoever submits a signed program chooses its `(input)`.
///   A program that acts on its input must treat it as the submitter's, not the
///   signer's.
/// - **Trust is anchored on the key's IRI.** The key is resolved through the kernel
///   at verify time, so whoever can write that resource can swap the key. Bind it from
///   a resource only the host controls.
/// - It runs in the same sandbox, under the same bounds, as `urn:lisp:eval`.
pub struct SignedRun {
    /// The key IRIs whose signatures this host accepts for code.
    trusted: Vec<String>,
}

/// Bind a `urn:lisp:run` accepting programs signed by any of `trusted` (public-
/// key resource IRIs, e.g. `urn:file:keys/agent.pub`, resolved through the
/// kernel at verify time).
pub fn run_signed(trusted: impl IntoIterator<Item = impl Into<String>>) -> SignedRun {
    SignedRun {
        trusted: trusted.into_iter().map(Into::into).collect(),
    }
}

#[async_trait]
impl Endpoint for SignedRun {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        source_only(inv, "urn:lisp:run")?;
        if !inv.capability.allows(CAP_LISP_RUN) {
            return Err(Error::Denied(
                format!("submitting a signed program requires the {CAP_LISP_RUN} capability")
                    .into(),
            ));
        }
        // The PROGRAM must be explicit — a signed artifact is named, never
        // ambiently piped (piped content is the program's DATA, below).
        let program = inv
            .inline_str("in")
            .map_err(|_| Error::MissingArgument("in (the signed program)".to_string()))?
            .to_string();
        let sig = inv
            .inline_str("sig")
            .map_err(|_| Error::MissingArgument("sig (the RDF signature-graph)".to_string()))?
            .to_string();
        let key = inv
            .inline_str("key")
            .map_err(|_| Error::MissingArgument("key (the public-key resource IRI)".to_string()))?
            .to_string();

        // Gate 1a: the key must be one this host TRUSTS for code. A valid
        // signature by an un-enrolled key is still a refusal — trust is the
        // host's declaration, not the signer's.
        if !self.trusted.contains(&key) {
            return Err(Error::Denied(
                format!("key `{key}` is not in this host's code-signing trust set").into(),
            ));
        }

        // Gate 1b: verify the program bytes against the signature-graph, through
        // the kernel (`urn:sign:verify` is open; the key resolves as a resource
        // and folds its freshness into this invocation like any dependency).
        let verify = Request::new(
            Verb::Source,
            Iri::parse("urn:sign:verify").expect("urn:sign:verify is a valid IRI"),
        )
        .with_arg("in", ArgRef::Inline(program.clone().into_bytes()))
        .with_arg("sig", ArgRef::Inline(sig.into_bytes()))
        .with_arg("key", ArgRef::Inline(key.clone().into_bytes()));
        let verdict = inv.issue(verify).await?;
        let verdict = String::from_utf8_lossy(&verdict.bytes).to_string();
        if !verdict.starts_with("valid") {
            return Err(Error::Denied(
                format!("program signature rejected ({key}): {verdict}").into(),
            ));
        }

        // Gates 2 + 3 live in run_eval: the session's capability bounds every
        // sub-request; the worker ceiling (and any Timeout overlay fronting this
        // binding) bounds compute. Piped/`data=` input is reachable via
        // `(input)` — unsigned DATA, never evaluated. `content` is still read,
        // undeclared, for a caller that names it (see `describe`).
        let input = first_str(inv, &["data", "content"])?;
        let args = Args {
            program: Some("in"),
            data: input.map_or("data", |(name, _)| name),
        };
        let input = input.map(|(_, data)| data.to_string());
        run_eval(inv, program, input, args).await
    }

    fn name(&self) -> &str {
        "lisp-run"
    }

    fn describe(&self) -> Description {
        Description::new("lisp-run")
            .title("Run a signed Lisp program")
            .summary(
                "Run a SIGNED program: `in` is the program, `sig` its RDF signature-graph, \
                 `key` the public-key resource IRI — which must be in this host's code-signing \
                 trust set, and whose signature must verify (via urn:sign:verify) before \
                 anything evaluates. The signature gates what may run; the session capability \
                 still gates what it may touch; the worker ceiling and any Timeout overlay \
                 bound compute. A piped value (data=, or content=) is the program's \
                 unsigned (input) data, never code. Requires `urn:cap:lisp:run`.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_LISP_RUN)
            .input(
                ArgSpec::new("in")
                    .summary("the signed program source")
                    .class(XSD_STRING),
            )
            .input(
                ArgSpec::new("sig")
                    .summary("the RDF signature-graph (Turtle) covering the program bytes")
                    .class(XSD_STRING),
            )
            .input(
                ArgSpec::new("key")
                    .summary("the public-key resource IRI (must be in the host's trust set)")
                    .class(XSD_STRING),
            )
            // `data` is the one input left once `in`, `sig` and `key` are named, so a
            // positional or piped value routes to it; a second optional `content` beside
            // it made the engine refuse the value as ambiguous (ledger #980). `content` is
            // still accepted at runtime.
            .input(
                ArgSpec::new("data")
                    .optional()
                    .summary(
                        "unsigned data the program reads via `(input)` (piped/positional; \
                         `content` is accepted too)",
                    )
                    .class(XSD_STRING),
            )
            .output(TEXT_PLAIN_UTF8)
    }
}

/// A program's caching opt-in, raised by a `(cacheable …)` builtin. Resolved to an
/// [`Expiry`] on the async side, where the kernel's clock is reachable.
enum CacheHint {
    /// `(cacheable expr)` — permanently cacheable ([`Expiry::Never`]).
    Permanent,
    /// `(cacheable/ttl secs expr)` — cacheable for `secs` seconds. Becomes an
    /// absolute [`Expiry::At`] via the kernel's clock.
    Ttl(u64),
}

impl CacheHint {
    /// The author's chosen expiry ceiling. A `Ttl` needs the kernel's injected
    /// clock to turn a max-age into an absolute deadline; a clockless kernel cannot
    /// evaluate a deadline, so it declines to cache (`Always`) rather than risk
    /// serving forever — mirroring ikigai-core's clockless `At` behavior.
    fn resolve(&self, inv: &Invocation<'_>) -> Expiry {
        match self {
            CacheHint::Permanent => Expiry::Never,
            CacheHint::Ttl(secs) => match inv.operational_now() {
                Some(now) => Expiry::At(now.plus_millis(secs.saturating_mul(1000))),
                None => Expiry::Always,
            },
        }
    }
}

/// The eval result's own expiry ceiling, from the two safety inputs. A mutating
/// verb (Sink/Delete) forces `Always` regardless of any opt-in — you cannot cache a
/// side effect. Otherwise the program's opt-in ceiling applies, defaulting to
/// `Always` (uncacheable) when it never opted in. The kernel then meets this with
/// the eval's dependency expiries, so the result is never fresher than its inputs.
fn decide_expiry(mutated: bool, author_expiry: Option<Expiry>) -> Expiry {
    if mutated {
        Expiry::Always
    } else {
        author_expiry.unwrap_or(Expiry::Always)
    }
}

/// What one eval produced, sent back by the worker: the rendered result plus the
/// two cacheability inputs observed DURING the run — whether any mutating verb was
/// issued (even a denied one), and the program's `(cacheable …)` opt-ins in program
/// order. [`run_eval`] resolves the hints against the invocation (a ttl needs the
/// kernel's clock) and decides the expiry; see [`decide_expiry`].
struct EvalOutcome {
    result: Result<String>,
    mutated: bool,
    hints: Vec<CacheHint>,
}

impl EvalOutcome {
    /// The outcome standing in for a worker that died instead of answering (its
    /// `result_tx` dropped mid-run, or its thread was already gone). The safe
    /// cacheability posture: `mutated` false + no hints ⇒ `Always` (uncacheable),
    /// and the error propagates first anyway.
    fn worker_died() -> Self {
        EvalOutcome {
            result: Err(Error::Endpoint(
                "lisp: evaluator thread panicked".to_string(),
            )),
            mutated: false,
            hints: Vec::new(),
        }
    }
}

/// One unit of work for a warm worker: source to evaluate, the sync scope's
/// [`SyncIssuer`] (which the worker installs as [`CURRENT_EVAL`] for the run), and
/// a rendezvous channel to return the [`EvalOutcome`].
struct EvalJob {
    src: String,
    /// The value the program reads via `(input)` — data handed to the program (a
    /// reactor's tuple, a piped body), kept distinct from `src` so a stored program is
    /// never fed its input as code.
    input: Option<String>,
    issuer: SyncIssuer,
    result_tx: SyncSender<EvalOutcome>,
    /// Shared with the caller's [`StopOnDrop`], so a caller that stops waiting can stop
    /// the program.
    job: Arc<Mutex<JobState>>,
}

/// Where one job stands, as both its caller and its worker see it.
enum JobState {
    /// Handed to a worker, not yet started.
    Pending,
    /// Running on an engine this controller can interrupt.
    Running(ThreadStateController),
    /// The caller stopped waiting before the program started: do not start it.
    Canceled,
    /// The caller stopped waiting while the program ran: it was interrupted.
    Stopped,
    /// Finished (or never run); nothing left to stop.
    Done,
}

/// Held by [`run_eval`]'s future. Dropped before the program finishes, it interrupts
/// the program's engine: Steel checks for an interrupt before EVERY instruction it
/// dispatches, and the flag stays set, so the error it raises cannot be caught — a
/// `with-handler` handler is code too, and its first instruction raises again. What
/// the interrupt cannot reach is a native call that runs no instructions (a huge
/// allocation); that is what the bounds are for.
struct StopOnDrop(Arc<Mutex<JobState>>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        match &*state {
            JobState::Pending => *state = JobState::Canceled,
            JobState::Running(controller) => {
                controller.interrupt();
                *state = JobState::Stopped;
            }
            JobState::Canceled | JobState::Stopped | JobState::Done => {}
        }
    }
}

/// The per-eval state a worker holds while a program runs: the scope's issuer the
/// verb builtins issue through, and the cacheability observations that return with
/// the result. Lives in [`CURRENT_EVAL`] for the duration of one run.
struct EvalCtx {
    issuer: SyncIssuer,
    /// Whether any mutating verb (Sink/Delete) was ISSUED — set from the verb before
    /// dispatch, so even a denied mutation still forbids caching.
    mutated: bool,
    /// The program's `(cacheable …)` opt-ins, in program order.
    hints: Vec<CacheHint>,
    /// Every kernel error a verb sub-request returned, in program order — kept
    /// TYPED, so an error the program leaves uncaught can be re-surfaced as itself
    /// rather than as the text Steel carried it in ([`retype_uncaught`]).
    failures: Vec<Error>,
}

thread_local! {
    /// The per-eval state of the eval currently running on THIS worker thread.
    /// The worker sets it before each run and takes (drops) it after; the verb
    /// builtins read it at call time. A worker runs one eval at a time, so this is
    /// unambiguous — and it is what lets the builtins, which capture nothing, route
    /// to the right (per-eval) sync scope.
    static CURRENT_EVAL: RefCell<Option<EvalCtx>> = const { RefCell::new(None) };
}

thread_local! {
    /// The `(input)` value of the eval currently running on THIS worker — the data a
    /// program reads (a reactor's tuple, a piped body), distinct from its source. Set per
    /// job by the worker, read by the `%input` primitive; a worker runs one eval at a time.
    static CURRENT_INPUT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The pool of idle warm workers (each an alive thread owning one warm engine,
/// addressed by its job sender). A busy worker is simply absent from the pool;
/// [`checkout_worker`] spawns a new one when none are idle — up to the
/// [`worker_ceiling`], the wire-eval compute governor's thread bound.
static POOL: OnceLock<Mutex<Vec<Sender<EvalJob>>>> = OnceLock::new();

/// Root evaluations in flight: the count the ceiling bounds. A root is an eval no other
/// eval is waiting on (a host's request, a peer's, a REPL's); the evals nested inside
/// it ride on its admission ([`admit`]).
static ROOT_EVALS: AtomicUsize = AtomicUsize::new(0);

/// Ceiling on concurrent ROOT evaluations, and on the idle workers the pool keeps.
/// Before this bound an unanswerable burst grew a thread per eval without limit (the
/// resource-exhaustion finding from the 2026-07-21 review, and a hard prerequisite for
/// serving eval over the wire). A host sets it with [`Limits::workers`] (it used to be
/// an environment variable, #214); the default is machine-fitness — the host's
/// available parallelism, floored at 8 — so ordinary concurrency (a scheduler pool, a
/// parallel test run) fits while a burst still meets a bound instead of a thread per
/// eval.
///
/// It bounds roots, not every eval (ledger #3458). When it bounded every live worker,
/// a program that called itself held one worker per level and ran the pool dry before
/// the kernel's depth budget was reached: it was refused as a busy pool (transient,
/// "retry") instead of as too deep, and while it ran every unrelated eval on the host
/// was refused too. A nested eval is bounded by its root instead: by the kernel's
/// depth budget, and by [`MAX_NESTED_EVALS`] behind it.
fn worker_ceiling() -> usize {
    limits().workers.max(1)
}

/// The most evals one root may have nested inside it at once — a backstop behind the
/// kernel's depth budget (`Kernel::with_max_depth`, default 64), which fires first on
/// a default kernel: each nested eval is at least one level deeper than its parent.
/// Past it, the nested eval is refused as too deep, as the kernel would refuse it.
const MAX_NESTED_EVALS: usize = ikigai_core::DEFAULT_MAX_DEPTH as usize;

/// What a root evaluation carries for the evals nested inside it.
struct Root {
    /// Evals nested inside this root that are running now.
    nested: AtomicUsize,
}

thread_local! {
    /// The root of the eval whose sub-requests THIS thread is serving right now. Set
    /// only while [`InRoot`] polls an eval's sync scope — which is where that eval's
    /// sub-requests are resolved — so an eval admitted while it is set is one the
    /// polling eval is waiting on: nested inside it, by construction.
    static AMBIENT_ROOT: RefCell<Option<Arc<Root>>> = const { RefCell::new(None) };
}

/// An eval's admission, released when its future completes or is dropped.
enum Admission {
    /// A root: holds one of the [`worker_ceiling`] slots.
    Root(Arc<Root>),
    /// Nested inside a running root: counted against that root alone.
    Nested(Arc<Root>),
}

impl Admission {
    fn root(&self) -> Arc<Root> {
        match self {
            Admission::Root(root) | Admission::Nested(root) => Arc::clone(root),
        }
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        match self {
            Admission::Root(_) => ROOT_EVALS.fetch_sub(1, Ordering::AcqRel),
            Admission::Nested(root) => root.nested.fetch_sub(1, Ordering::AcqRel),
        };
    }
}

/// Admit an eval. An eval issued from inside another (it is deeper than the host's
/// request, and an eval's sync scope is resolving it on this thread) rides on that
/// eval's root and never meets the ceiling, so one request's recursion cannot hold
/// the pool: it meets the kernel's depth budget, permanent and typed, as designed. Any
/// other eval is a root, and at the ceiling its refusal is a typed, transient
/// [`Error::Unavailable`] — so a caller's Retry/CircuitBreaker overlays engage, and a
/// saturated host degrades loudly instead of growing threads without bound.
fn admit(inv: &Invocation<'_>) -> Result<Admission> {
    let ambient = AMBIENT_ROOT.with(|slot| slot.borrow().clone());
    if let (true, Some(root)) = (inv.depth() > 0, ambient) {
        let nested = root.nested.fetch_add(1, Ordering::AcqRel) + 1;
        let admission = Admission::Nested(root);
        if nested > MAX_NESTED_EVALS {
            return Err(Error::DepthExceeded {
                depth: inv.depth(),
                target: inv.request.target.clone(),
            });
        }
        return Ok(admission);
    }
    // CAS loop, so two racing roots can't both take the last slot.
    let ceiling = worker_ceiling();
    let mut live = ROOT_EVALS.load(Ordering::Relaxed);
    loop {
        if live >= ceiling {
            return Err(Error::Unavailable(format!(
                "lisp: all {ceiling} eval workers are busy (transient — retry, or raise \
                 the host's ikigai-lisp Limits::workers)"
            )));
        }
        match ROOT_EVALS.compare_exchange_weak(live, live + 1, Ordering::AcqRel, Ordering::Relaxed)
        {
            Ok(_) => break,
            Err(current) => live = current,
        }
    }
    Ok(Admission::Root(Arc::new(Root {
        nested: AtomicUsize::new(0),
    })))
}

/// An eval's sync-scope future, polled with its root as this thread's
/// [`AMBIENT_ROOT`] — the previous one restored after every poll, so the marker never
/// outlives the poll that set it.
struct InRoot<F> {
    root: Arc<Root>,
    inner: F,
}

impl<F: std::future::Future + Unpin> std::future::Future for InRoot<F> {
    type Output = F::Output;

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<F::Output> {
        struct Restore(Option<Arc<Root>>);
        impl Drop for Restore {
            fn drop(&mut self) {
                let previous = self.0.take();
                AMBIENT_ROOT.with(|slot| *slot.borrow_mut() = previous);
            }
        }
        let this = &mut *self;
        let previous = AMBIENT_ROOT.with(|slot| slot.borrow_mut().replace(Arc::clone(&this.root)));
        let _restore = Restore(previous);
        std::pin::Pin::new(&mut this.inner).poll(cx)
    }
}

/// Take an idle worker, or spawn a fresh warm one. Admission ([`admit`]) has already
/// bounded how many evals can be running; this only finds each one a thread.
fn checkout_worker() -> Result<Sender<EvalJob>> {
    let pool = POOL.get_or_init(|| Mutex::new(Vec::new()));
    if let Some(worker) = pool.lock().unwrap().pop() {
        return Ok(worker);
    }
    let (job_tx, job_rx) = std::sync::mpsc::channel::<EvalJob>();
    // An explicit stack: Steel's front end recurses per level of nesting, and an
    // overflow aborts the process, so the stack is sized for the deepest input the
    // bounds admit (see `limits.rs`) rather than left at a spawned thread's 2 MiB.
    std::thread::Builder::new()
        .name("ikigai-lisp-eval".to_string())
        .stack_size(limits().worker_stack_bytes)
        .spawn(move || worker_loop(job_rx))
        .map_err(|e| Error::Unavailable(format!("lisp: an eval worker failed to start: {e}")))?;
    Ok(job_tx)
}

/// Return a worker to the idle pool for reuse. Only ever called for a worker that
/// completed a run cleanly (a panicked worker is dropped, not re-pooled).
/// The pool keeps at most [`worker_ceiling`] idle workers; a worker past that (one a
/// deep recursion needed) is let go, and its thread exits.
fn check_in_worker(worker: Sender<EvalJob>) {
    if let Some(pool) = POOL.get() {
        let mut idle = pool.lock().unwrap();
        if idle.len() < worker_ceiling() {
            idle.push(worker);
        }
    }
}

/// A worker: serve each job on an engine built for it alone, and build the next
/// one after answering, while the worker is idle.
///
/// An engine is never reused. Steel's `Engine::clone` shares the COMPILER between
/// the clones (its symbol table, its macro scope, its `defmacro` kernel and its
/// sources), so a per-eval clone of a warm template isolated values but not
/// definitions: a `define-syntax` from one eval rewrote the next caller's program,
/// a verified signed program included, and a name from an earlier eval read as
/// `#<void>` (audit round 6, ledger #903). A fresh engine has a fresh compiler, so
/// nothing one evaluation defines can reach another. It costs one engine build per
/// eval; building it AHEAD keeps that cost off the request path whenever the worker
/// has a moment between jobs (see the module docs for the measurement).
fn worker_loop(job_rx: Receiver<EvalJob>) {
    let mut next = build_engine();
    while let Ok(job) = job_rx.recv() {
        // Install this eval's issuer + `(input)` data for the builtins to reach.
        CURRENT_EVAL.with(|slot| {
            *slot.borrow_mut() = Some(EvalCtx {
                issuer: job.issuer,
                mutated: false,
                hints: Vec::new(),
                failures: Vec::new(),
            })
        });
        CURRENT_INPUT.with(|slot| *slot.borrow_mut() = job.input);
        let mut engine = next;
        // Publish this engine's interrupt to the caller — unless the caller has already
        // stopped waiting, in which case the program never starts.
        let started = {
            let mut state = lock(&job.job);
            if matches!(*state, JobState::Canceled) {
                false
            } else {
                *state = JobState::Running(engine.get_thread_state_controller());
                true
            }
        };
        // CATCH the panic here, where its payload still exists. A Steel VM panic used to
        // kill the worker and drop `result_tx`, so the caller learned only "evaluator
        // thread panicked" — true, useless, and identical for every cause.
        let result = if !started {
            Err(stopped())
        } else {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_program(&mut engine, job.src)
            })) {
                Ok(result) => result.map_err(explain_isolation),
                Err(payload) => Err(Error::Endpoint(format!(
                    "lisp: evaluator panicked: {}",
                    panic_message(&payload)
                ))),
            }
        };
        let result = match std::mem::replace(&mut *lock(&job.job), JobState::Done) {
            JobState::Stopped => Err(stopped()),
            _ => result,
        };
        // Take back the per-eval state and DROP the issuer before handing back the
        // outcome: the sync scope's drain ends when every issuer clone is gone, so
        // releasing it here lets the scope close promptly once the outcome lands.
        let ctx = CURRENT_EVAL
            .with(|slot| slot.borrow_mut().take())
            .expect("a running eval installed its context");
        CURRENT_INPUT.with(|slot| *slot.borrow_mut() = None);
        let EvalCtx {
            issuer,
            mutated,
            hints,
            failures,
        } = ctx;
        drop(issuer);
        let result = retype_uncaught(result, &failures);
        let _ = job.result_tx.send(EvalOutcome {
            result,
            mutated,
            hints,
        });
        // The caller has its answer; retire this eval's engine and build the next
        // one now, so the next job finds it ready.
        drop(engine);
        next = build_engine();
    }
}

/// Lock a job's state, through a poisoned lock: the state is a plain enum, whole after
/// any panic.
fn lock(job: &Mutex<JobState>) -> std::sync::MutexGuard<'_, JobState> {
    job.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The outcome of a program its caller stopped waiting for. Nobody reads it (the caller
/// is gone); it is typed so that it could not be mistaken for the program's answer.
fn stopped() -> Error {
    Error::Timeout("lisp: the evaluation was stopped: its caller stopped waiting".to_string())
}

/// Re-surface an uncaught kernel error AS ITSELF.
///
/// A verb builtin hands the program a kernel error as text (a Steel error value
/// is a string), so one the program does not catch leaves `engine.run` as
/// `Endpoint("lisp: Error: Generic: \"<text>\"")` — and a typed `Denied` from a
/// cap-gated resource the program reached, or a transient `Unavailable` from a
/// saturated dependency, would reach the caller as an opaque endpoint failure:
/// permanent-looking, nothing a Retry overlay or an agent can act on without
/// sniffing the message. Instead every kernel error a sub-request returned is
/// recorded typed, in program order, and when the uncaught error IS one of them,
/// untouched ([`uncaught_text`]), that typed error is the eval's result.
///
/// The match is EXACT, never a substring (ledger #980). The failures include the
/// ones the program CAUGHT, so a program that catches a refusal and raises its own
/// error quoting it — `(error (string-append "drain: refused: " (to-string e)))` —
/// carries a recorded failure's text inside its own, and a substring match threw the
/// program's words away and answered with the refusal it quoted. A program's own
/// `(error …)` is never mistaken for a verb's: Steel renders it with a space before
/// the first argument and never as a quoted literal, so it stays an `Endpoint` error.
fn retype_uncaught(result: Result<String>, failures: &[Error]) -> Result<String> {
    let Err(Error::Endpoint(text)) = result else {
        return result;
    };
    let typed = failures
        .iter()
        .rev()
        .find(|failure| text == uncaught_text(failure));
    Err(typed.cloned().unwrap_or(Error::Endpoint(text)))
}

/// The exact text a verb failure the program did NOT catch leaves the eval with: the
/// builtin returned the kernel error's text as its `Err`, which Steel raises as a
/// `Generic` error carrying that text as a string literal, and [`run_program`] prefixes
/// `lisp: `. Built with Steel's own [`SteelErr`] rendering, so the shape is Steel's,
/// not a copy of it (pinned by the exact `=0.8.3` dependency and `tests/retype.rs`).
fn uncaught_text(failure: &Error) -> String {
    let raised = SteelErr::new(ErrorKind::Generic, format!("{:?}", failure.to_string()));
    format!("lisp: {raised}")
}

/// The human-readable half of a panic payload, which is a `&str` or a `String`.
fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// Guidance for an identifier steel cannot resolve. The commonest cause in a REPL
/// is a definition made in an EARLIER evaluation, which is not in scope by design.
const ISOLATION_HINT: &str = "if it was defined in an earlier evaluation: each evaluation \
     is isolated, so a definition from an earlier one is not in scope. Put the definitions \
     and the call in the SAME program (e.g. transclude a prelude with `$a{urn:lisp:aliases}`).";

/// Attach [`ISOLATION_HINT`] to steel's free-identifier error, in both of the
/// spellings it uses (a compile-time `FreeIdentifier`, a runtime `free identifier`).
fn explain_isolation(error: Error) -> Error {
    match error {
        Error::Endpoint(text)
            if text.contains("FreeIdentifier") || text.contains("free identifier") =>
        {
            Error::Endpoint(format!("{text} — {ISOLATION_HINT}"))
        }
        other => other,
    }
}

/// Build one evaluation's engine: Steel's sandboxed engine with the verb primitives
/// registered and the Scheme [`PRELUDE`] run, then locked down to the allowlist
/// (`src/sandbox.rs`). Each engine serves exactly one evaluation (see [`worker_loop`]).
fn build_engine() -> Engine {
    let mut engine = build_unlocked_engine();
    sandbox::lock_down(&mut engine);
    engine
}

/// [`build_engine`] before [`sandbox::lock_down`]: Steel's sandboxed engine with the
/// primitives registered and the prelude run. Never handed a program; the sandbox's tests
/// read its stdlib from here.
///
/// Nothing here creates Steel's home directory (`$STEEL_HOME`, else `~/.steel`, else
/// `$XDG_DATA_HOME/steel`). Up to 0.3.0 this crate created it. Nothing a program can do reads
/// it: it holds `cogs/` for path `require` (refused by [`sandbox::screen`] and
/// [`sandbox::lock_down`]'s resolver), `native/` for dylibs (blocked by `new_sandboxed`) and
/// `cached-modules/`, which `steel-core` 0.8.3 never reads or writes
/// (`CompiledModuleCache::cache_module` and `cached_mut` have no callers). Steel still needs
/// the home PATH (every engine build unwraps it), but not the directory (ledger #921).
/// [`quiet_steel_home`] keeps Steel from printing to stderr when it cannot create that
/// directory (ledger #3180).
fn build_unlocked_engine() -> Engine {
    quiet_steel_home();
    let mut engine = Engine::new_sandboxed();
    register_primitives(&mut engine);
    for stage in PRELUDE_STAGES {
        engine
            .run(stage)
            .expect("lisp: prelude is a constant and must compile");
    }
    engine
}

/// Keep Steel from printing to stderr on an account without `~/.local/share` (ledger #3180).
///
/// The first engine build in a process resolves Steel's home once. With no `STEEL_HOME` and
/// no `~/.steel`, Steel takes `$XDG_DATA_HOME/steel` (default `~/.local/share/steel`) and
/// creates it with `create_dir`, not `create_dir_all`. When the data home is missing, that
/// fails and Steel prints `Unable to create steel home directory …` to stderr. The Lisp
/// output is fine, but the line leaks into transcripts.
///
/// In that case, and only then, this sets `STEEL_HOME` to the same path before Steel reads
/// it. Steel takes a `STEEL_HOME` as given, without trying to create it. Steel ends up with
/// the path it would have used anyway, still no directory, and nothing on stderr. Every other
/// case is left alone: a host that sets `STEEL_HOME`, has a `~/.steel` or has a data home
/// sees no change. Creating the directory instead would write to the host's home, which this
/// crate stopped doing in 0.3.1.
///
/// The variable is set at most once per process, before the first engine is built. It is
/// visible to the rest of the process and inherited by its children. As with any
/// `set_var`, C code that reads the environment on another thread at that moment races the
/// write. A host that cannot accept that sets `STEEL_HOME` itself at startup, and then this
/// sets nothing.
fn quiet_steel_home() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let env_home = std::env::var_os("HOME").filter(|home| !home.is_empty());
        #[allow(
            clippy::disallowed_methods,
            reason = "ambient: fs: Steel reads STEEL_HOME/HOME itself; this probe only decides whether to set STEEL_HOME to avoid a failed directory creation"
        )]
        let exists = |path: &Path| path.exists();
        let unwritable = unwritable_steel_home(
            std::env::var_os("STEEL_HOME").is_some(),
            env_home.map(PathBuf::from),
            std::env::var_os("XDG_DATA_HOME"),
            std::env::home_dir(),
            exists,
        );
        if let Some(path) = unwritable {
            std::env::set_var("STEEL_HOME", path);
        }
    });
}

/// The home `steel-core` 0.8.3 would fail to create, printing to stderr, or `None` when it
/// would not print. This follows `STEEL_HOME` in its `compiler/modules.rs`: an explicit
/// `STEEL_HOME` (`steel_home_set`); else `$HOME/.steel` if it exists (`env_home`, `HOME`
/// alone, as Steel's `env_home` crate reads it); else `steel` in the XDG data home, which is
/// an absolute `XDG_DATA_HOME`, else `.local/share` under `home` (`std::env::home_dir`, as
/// Steel's `xdg` crate reads it). Steel creates that last one only if it is missing, and
/// creation fails when the data home is missing too. Pure apart from `exists`, so the order is
/// tested without touching the process environment.
fn unwritable_steel_home(
    steel_home_set: bool,
    env_home: Option<PathBuf>,
    xdg_data_home: Option<OsString>,
    home: Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if cfg!(windows) || steel_home_set {
        return None;
    }
    if env_home.is_some_and(|home| exists(&home.join(".steel"))) {
        return None;
    }
    let data_home = xdg_data_home
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home.map(|home| home.join(".local").join("share")))?;
    let steel = data_home.join("steel");
    (!exists(&steel) && !exists(&data_home)).then_some(steel)
}

#[cfg(test)]
mod steel_home {
    use super::unwritable_steel_home;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    fn path(value: &str) -> Option<PathBuf> {
        Some(PathBuf::from(value))
    }

    /// `exists` over a fixed set of paths.
    fn only<'a>(present: &'a [&'a str]) -> impl Fn(&Path) -> bool + 'a {
        move |path| present.iter().any(|p| Path::new(p) == path)
    }

    #[test]
    fn a_missing_data_home_is_pinned() {
        assert_eq!(
            unwritable_steel_home(false, path("/h"), None, path("/h"), only(&["/h"])),
            path("/h/.local/share/steel")
        );
    }

    #[test]
    fn an_explicit_steel_home_is_left_alone() {
        assert_eq!(
            unwritable_steel_home(true, path("/h"), None, path("/h"), only(&[])),
            None
        );
    }

    #[test]
    fn a_dot_steel_is_left_alone() {
        assert_eq!(
            unwritable_steel_home(false, path("/h"), None, path("/h"), only(&["/h/.steel"])),
            None
        );
    }

    #[test]
    fn an_existing_data_home_is_left_alone() {
        let exists = only(&["/h/.local/share"]);
        assert_eq!(
            unwritable_steel_home(false, path("/h"), None, path("/h"), exists),
            None
        );
    }

    #[test]
    fn an_absolute_xdg_data_home_wins_and_a_relative_one_is_ignored() {
        let xdg = Some(OsString::from("/xdg"));
        assert_eq!(
            unwritable_steel_home(false, path("/h"), xdg, path("/h"), only(&[])),
            path("/xdg/steel")
        );
        let relative = Some(OsString::from("xdg"));
        assert_eq!(
            unwritable_steel_home(false, path("/h"), relative, path("/h"), only(&[])),
            path("/h/.local/share/steel")
        );
    }

    #[test]
    fn no_home_at_all_is_left_alone() {
        assert_eq!(
            unwritable_steel_home(false, None, None, None, only(&[])),
            None
        );
    }
}

/// Run `src` on `engine` (built for this eval alone) and render its last value. Returns the
/// rendered text, or a lisp/eval error.
fn run_program(engine: &mut Engine, src: String) -> Result<String> {
    sandbox::screen(&src).map_err(|why| Error::Denied(format!("lisp: {why}").into()))?;
    let values = engine.run(src).map_err(|e| {
        let text = format!("lisp: {e}");
        // A refused name the program called and did not catch is the sandbox saying no:
        // a permanent, typed refusal, like the screen's.
        if text.contains(sandbox::REFUSAL_MARK) {
            Error::Denied(text.into())
        } else {
            Error::Endpoint(text)
        }
    })?;
    Ok(values.last().map(render_value).unwrap_or_default())
}

/// Render a Steel value as text: a string yields its raw contents (no reader
/// quotes), everything else its `Display` (`3`, `#t`, `'(1 2)`, …).
fn render_value(value: &SteelVal) -> String {
    match value {
        SteelVal::StringV(s) => s.to_string(),
        other => other.to_string(),
    }
}

/// Register the fixed-arity verb primitives the Scheme [`PRELUDE`] wraps. Each
/// closure is `Send + Sync + 'static` (it captures nothing), reads the current
/// eval's [`SyncIssuer`] from [`CURRENT_EVAL`], and blocks on `issuer.issue` —
/// an `Err` becomes a catchable Steel error via Steel's `Result` conversion.
/// Registered on every engine as it is built.
fn register_primitives(engine: &mut Engine) {
    engine.register_fn("%source", |iri: String| call(Verb::Source, iri, Vec::new()));
    engine.register_fn("%source-in", |iri: String, input: String| {
        call(Verb::Source, iri, vec![("in".to_string(), input)])
    });
    engine.register_fn("%sink", |iri: String, content: String| {
        call(Verb::Sink, iri, vec![("content".to_string(), content)])
    });
    engine.register_fn("%meta", |iri: String| {
        call(
            Verb::Meta,
            iri,
            vec![("as".to_string(), "text/turtle".to_string())],
        )
    });
    engine.register_fn("%meta-as", |iri: String, as_type: String| {
        call(Verb::Meta, iri, vec![("as".to_string(), as_type)])
    });
    engine.register_fn("%exists", |iri: String| call(Verb::Exists, iri, Vec::new()));
    engine.register_fn("%delete", |iri: String| call(Verb::Delete, iri, Vec::new()));
    // `(input)` — the data handed to this eval (empty string if none). Reads the
    // per-job thread-local, so a stored program reaches its input without it being source.
    // The prelude's `read` checks what it is about to parse: the reader recurses per
    // level of nesting, and an overflow aborts the process (C-B6).
    engine.register_fn("%read-check", |text: String| {
        limits::check_nesting("the data being read", &text).map(|()| true)
    });
    engine.register_fn("%input", || {
        CURRENT_INPUT.with(|slot| slot.borrow().clone().unwrap_or_default())
    });
    // The homoiconic SPARQL builtin: adapt the quoted `SteelVal` onto `ikigai-sexpr`'s
    // neutral `Sexpr` datum, compile it to a SPARQL SELECT with the pure, kernel-free
    // `ikigai_sexpr::sexpr_to_sparql`, and issue it as a Source `query=` to
    // `urn:sparql:select`. An adapt or compile error becomes a catchable Steel error,
    // exactly like a denied verb.
    engine.register_fn(
        "%sparql-select",
        |query: SteelVal| -> std::result::Result<String, String> {
            let sexpr = steelval_to_sexpr(&query).map_err(|e| format!("{e}"))?;
            let sparql = ikigai_sexpr::sexpr_to_sparql(&sexpr).map_err(|e| format!("{e}"))?;
            call(
                Verb::Source,
                "urn:sparql:select".to_string(),
                vec![("query".to_string(), sparql)],
            )
        },
    );
    // The general named-argument verb: `(invoke 'verb iri "name" val …)`. Where the
    // friendly `(source …)`/`(sink …)` wrappers carry one conventional argument (the
    // 93% case), this reaches ANY endpoint's full argument surface — `key=` for
    // signing, `into=`/`type=` for key generation, `graph=` for a scoped query — so
    // a Lisp program can drive every action the substrate offers, not just the
    // single-input ones. The flat trailing list is paired up name→value; the verb
    // is carried, so a Sink/Delete issued this way still forbids caching.
    engine.register_fn(
        "%verb-args",
        |verb: String, iri: String, args: SteelVal| -> std::result::Result<String, String> {
            let verb = parse_verb(&verb)?;
            let pairs = steelval_to_pairs(&args)?;
            call(verb, iri, pairs)
        },
    );
    // The homoiconic graph builtin: the graph-authoring dual of `(sparql-select …)`.
    // Adapt the quoted `(graph …)` `SteelVal` onto the neutral `Sexpr` datum and
    // compile it to canonical RDF **Turtle** with the pure, kernel-free
    // `ikigai_sexpr::sexpr_to_turtle` — the SAME compiler the `urn:rdf:from-sexpr`
    // transreptor uses, so the datum is portable between the two. Returns the Turtle
    // text (a pure transform — nothing to issue), ready to `(sink …)`, sign, or diff.
    engine.register_fn(
        "%graph",
        |g: SteelVal| -> std::result::Result<String, String> {
            let sexpr = steelval_to_sexpr(&g).map_err(|e| format!("{e}"))?;
            ikigai_sexpr::sexpr_to_turtle(&sexpr).map_err(|e| format!("{e}"))
        },
    );
    // The opt-in signals: fire-and-forget cache hints (no reply). The Scheme
    // `(cacheable …)` wrappers call these, then return the evaluated value.
    engine.register_fn("%cache-permanent", || cache_hint(CacheHint::Permanent));
    engine.register_fn("%cache-ttl", |secs: isize| {
        // A negative max-age is meaningless; clamp to 0 (immediately stale) rather
        // than wrapping to a huge deadline.
        cache_hint(CacheHint::Ttl(secs.max(0) as u64))
    });
}

/// Raise a caching opt-in for the current eval: record a [`CacheHint`] in its
/// per-eval state, to return with the outcome. Fire-and-forget — [`run_eval`]
/// folds it into the result's expiry; there is nothing to park on. A missing
/// context is ignored (no eval is running). Returns `true` so the Scheme wrapper
/// has a value to discard.
fn cache_hint(hint: CacheHint) -> bool {
    CURRENT_EVAL.with(|slot| {
        if let Some(ctx) = slot.borrow_mut().as_mut() {
            ctx.hints.push(hint);
        }
    });
    true
}

/// Issue one verb through the current eval's [`SyncIssuer`], blocking THIS worker
/// thread until the representation (or error) comes back — the synchronous face
/// every Steel verb builtin calls. `args` are the named kernel arguments (already
/// coerced to strings). The issuer is read from [`CURRENT_EVAL`], so a builtin
/// reaches whichever eval is running on this worker; the sub-request is resolved under the minting invocation's
/// capability, and a kernel error (including a typed `Denied`) becomes the `Err`
/// string the builtin re-raises as a catchable Steel error. When the sync scope
/// was dropped mid-run (a fired Timeout governor), the issue fails cleanly — the
/// catchable error that unwinds a timed-out program and releases its worker.
fn call(
    verb: Verb,
    iri: String,
    args: Vec<(String, String)>,
) -> std::result::Result<String, String> {
    // Observe a mutating verb BEFORE anything can fail: even a denied — or
    // malformed — mutation attempt forbids caching this eval.
    let issuer = CURRENT_EVAL
        .with(|slot| {
            slot.borrow_mut().as_mut().map(|ctx| {
                if verb.is_mutating() {
                    ctx.mutated = true;
                }
                ctx.issuer.clone()
            })
        })
        .ok_or_else(|| "lisp: no active eval context".to_string())?;
    let parsed = Iri::parse(&iri).map_err(|e| format!("lisp: invalid IRI `{iri}`: {e}"))?;
    let mut request = Request::new(verb, parsed);
    for (name, value) in args {
        request = request.with_arg(name.as_str(), ArgRef::Inline(value.into_bytes()));
    }
    match issuer.issue(request) {
        Ok(repr) => String::from_utf8(repr.bytes)
            .map_err(|_| format!("lisp: `{iri}` returned non-UTF-8 bytes")),
        Err(e) => {
            // The program sees the text (catchable); the worker keeps the type, so
            // an uncaught one leaves the eval as itself — see `retype_uncaught`.
            let text = e.to_string();
            CURRENT_EVAL.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    ctx.failures.push(e);
                }
            });
            Err(text)
        }
    }
}

/// Map a verb name (from `(invoke 'source …)`, lowercased by convention) to its
/// [`Verb`]. An unknown name is a clear, catchable error — never a panic.
fn parse_verb(name: &str) -> std::result::Result<Verb, String> {
    match name {
        "source" => Ok(Verb::Source),
        "sink" => Ok(Verb::Sink),
        "meta" => Ok(Verb::Meta),
        "exists" => Ok(Verb::Exists),
        "delete" => Ok(Verb::Delete),
        other => Err(format!(
            "invoke: unknown verb `{other}` (use source/sink/meta/exists/delete)"
        )),
    }
}

/// Adapt a flat Steel list of alternating name/value terms — an `(invoke …)`'s
/// trailing `pairs` — into named-argument pairs. Names and values are coerced to
/// strings ([`coerce_arg`]). An odd length (a dangling name) or an unsupported term
/// is a clear, catchable error, mapped to a Steel error at the builtin.
fn steelval_to_pairs(value: &SteelVal) -> std::result::Result<Vec<(String, String)>, String> {
    let list = match value {
        SteelVal::ListV(list) => list,
        _ => return Err("invoke: expected a list of name/value arguments".to_string()),
    };
    let flat: Vec<&SteelVal> = list.iter().collect();
    if !flat.len().is_multiple_of(2) {
        return Err(
            "invoke: named arguments must come in name value pairs (dangling name)".to_string(),
        );
    }
    let mut pairs = Vec::with_capacity(flat.len() / 2);
    for pair in flat.as_chunks::<2>().0 {
        pairs.push((coerce_arg(pair[0])?, coerce_arg(pair[1])?));
    }
    Ok(pairs)
}

/// Coerce a Steel value used as an argument name or value into a string: a string is
/// its raw contents, a symbol its text (so `'key` reads as a name), an integer its
/// digits. Any other term is unsupported as an argument — a clear, catchable error.
fn coerce_arg(value: &SteelVal) -> std::result::Result<String, String> {
    match value {
        SteelVal::StringV(s) => Ok(s.to_string()),
        SteelVal::SymbolV(s) => Ok(s.to_string()),
        SteelVal::IntV(n) => Ok(n.to_string()),
        other => Err(format!("invoke: unsupported argument term {other}")),
    }
}

// =====================================================================================
// The Steel → `Sexpr` adapter — the ONLY compiler-side code this crate still owns.
//
// The sexpr→SPARQL compiler now lives in `ikigai-sexpr` (single source of truth) over
// its neutral, language-agnostic `Sexpr` datum. All this crate does is map the quoted
// `SteelVal` the `(sparql-select …)` builtin receives onto that datum; the pure,
// kernel-free `ikigai_sexpr::sexpr_to_sparql` does the rest. An unsupported Steel
// variant is a clear, catchable error — mapped to a Steel error at the builtin, exactly
// like a compile error or a denied verb — never a panic.
// =====================================================================================

/// Adapt a Steel value into `ikigai-sexpr`'s neutral [`Sexpr`] datum: `ListV`→`List`,
/// `SymbolV`→`Symbol`, `StringV`→`Str`, and an integer (`IntV`, or an integral `NumV`)
/// →`Int`. Any other variant — including a non-integral/non-finite float — is an
/// unsupported term, returned as an [`Error::Endpoint`] the `(sparql-select …)` builtin
/// surfaces as a catchable Steel error. This is the whole seam between Steel's value
/// model and the language-agnostic compiler.
fn steelval_to_sexpr(value: &SteelVal) -> Result<Sexpr> {
    adapt(value, 0, limits().max_nesting)
}

/// [`steelval_to_sexpr`] at `depth`: a value nested past `max` is refused before the
/// recursion — here, and in `ikigai-sexpr`'s compilers after it — can outrun the stack
/// (C-B4; a program builds such a value in a loop, so no text bound sees it).
fn adapt(value: &SteelVal, depth: usize, max: usize) -> Result<Sexpr> {
    match value {
        SteelVal::ListV(list) => {
            if depth >= max {
                return Err(Error::Endpoint(format!(
                    "the value nests more than {max} levels deep (ikigai-lisp \
                     Limits::max_nesting)"
                )));
            }
            let mut items = Vec::with_capacity(list.len());
            for v in list.iter() {
                items.push(adapt(v, depth + 1, max)?);
            }
            Ok(Sexpr::List(items))
        }
        SteelVal::SymbolV(s) => Ok(Sexpr::Symbol(s.to_string())),
        SteelVal::StringV(s) => Ok(Sexpr::Str(s.to_string())),
        SteelVal::IntV(n) => Ok(Sexpr::Int(*n as i64)),
        // A float that happens to hold an integer value maps to `Int`; a fractional or
        // non-finite float has no home in the neutral datum and is an unsupported term.
        // `as i64` saturates, so an integral float outside i64 is refused rather than
        // rewritten to i64::MAX (C-R5). 2^63 is exactly representable; i64 stops below it.
        SteelVal::NumV(n) if n.is_finite() && n.fract() == 0.0 => {
            if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(n) {
                Ok(Sexpr::Int(*n as i64))
            } else {
                Err(Error::Endpoint(format!(
                    "the number {n} is outside the i64 range an s-expression integer holds"
                )))
            }
        }
        other => Err(Error::Endpoint(format!(
            "sparql-select: unsupported term in query s-expr: {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;
    use ikigai_core::{Capability, FnEndpoint, Kernel, Result as CoreResult};
    use std::sync::Arc;

    /// A stub Sink that denies unless the capability grants `urn:cap:test:write` —
    /// a stand-in for a real cap-gated write target, so the "denied sink" oracle
    /// exercises the genuine `Denied → catchable Steel error` path.
    struct DenyingVault;

    #[async_trait]
    impl Endpoint for DenyingVault {
        async fn invoke(&self, inv: &Invocation<'_>) -> CoreResult<Representation> {
            if inv.request.verb == Verb::Sink && !inv.capability.allows("urn:cap:test:write") {
                return Err(Error::Denied("vault: no write grant".into()));
            }
            Ok(Representation::new(text_plain_utf8(), b"stored".to_vec()))
        }
    }

    /// A kernel that binds the real `ikigai-fn` module (for `urn:iki:fn:toUpper`), the
    /// Lisp eval endpoint, and the denying vault.
    fn kernel() -> Kernel {
        // A no-input constant resource, to exercise single-argument `(source iri)`.
        let ping = FnEndpoint::new("ping", |_inv: &Invocation<'_>| {
            Ok(Representation::new(text_plain_utf8(), b"pong".to_vec()))
        });
        // A permanently-cacheable source (`Expiry::Never`) and a volatile one
        // (`Expiry::Always`, the default) — so a `(cacheable (source …))` can be
        // shown to inherit its input's volatility.
        let pure = FnEndpoint::new("pure", |_inv: &Invocation<'_>| {
            Ok(Representation::new(text_plain_utf8(), b"pure".to_vec()).cacheable())
        });
        let volatile = FnEndpoint::new("volatile", |_inv: &Invocation<'_>| {
            Ok(Representation::new(text_plain_utf8(), b"live".to_vec()))
        });
        // A cacheable source that declares a golden thread for its mutable state —
        // to prove those threads flow onto a cached eval automatically (the module
        // never sets threads; cutting this thread invalidates the eval that read it).
        let threaded = FnEndpoint::new("threaded", |_inv: &Invocation<'_>| {
            Ok(Representation::new(text_plain_utf8(), b"v1".to_vec())
                .cacheable()
                .depends_on("urn:test:threaded"))
        });
        let space = ikigai_fn::space()
            .bind(Exact::new("urn:lisp:eval"), eval())
            .bind(Exact::new("urn:test:vault"), DenyingVault)
            .bind(Exact::new("urn:test:ping"), ping)
            .bind(Exact::new("urn:test:pure"), pure)
            .bind(Exact::new("urn:test:volatile"), volatile)
            .bind(Exact::new("urn:test:threaded"), threaded)
            // A stored program bound as an endpoint: it reads its piped input as DATA.
            .bind(
                Exact::new("urn:test:echo-prog"),
                program("echo-prog", r#"(string-append "got: " (input))"#),
            );
        Kernel::new(Arc::new(space))
    }

    fn lisp_cap() -> Capability {
        Capability::scoped(["urn:cap:lisp"])
    }

    /// Evaluate `src` (passed as `in`) under `cap`, returning the whole `Result`.
    fn try_eval(cap: &Capability, src: &str) -> CoreResult<Representation> {
        let request = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
            .with_arg("in", ArgRef::Inline(src.as_bytes().to_vec()));
        block_on(kernel().issue(request, cap))
    }

    /// Evaluate and return the body text (panicking on error).
    fn eval_ok(cap: &Capability, src: &str) -> String {
        String::from_utf8(try_eval(cap, src).unwrap().bytes).unwrap()
    }

    // ---- the five oracle tests --------------------------------------------

    #[test]
    fn pure_sexpr_evaluates() {
        // The evaluator works: a pure form with no verbs.
        assert_eq!(eval_ok(&lisp_cap(), "(+ 1 2)"), "3");
    }

    #[test]
    fn verb_as_function_through_the_kernel() {
        // `(source iri input)` issues a Source sub-request to a REAL sibling module
        // (ikigai-fn) — verb-as-function across a genuine module boundary.
        assert_eq!(
            eval_ok(&lisp_cap(), r#"(source "urn:iki:fn:toUpper" "hi")"#),
            "HI"
        );
    }

    #[test]
    fn input_is_empty_without_data_but_reads_the_data_arg() {
        // A bare eval has no `(input)` → empty string; `data=` supplies it, distinct from
        // the program source (`in`).
        assert_eq!(eval_ok(&lisp_cap(), "(input)"), "");
        let request = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
            .with_arg(
                "in",
                ArgRef::Inline(b"(string-append \"hi \" (input))".to_vec()),
            )
            .with_arg("data", ArgRef::Inline(b"there".to_vec()));
        let rep = block_on(kernel().issue(request, &lisp_cap())).unwrap();
        assert_eq!(String::from_utf8(rep.bytes).unwrap(), "hi there");
    }

    #[test]
    fn a_stored_program_reads_its_piped_input_as_data() {
        // The reactor's model: Source a bound program with the tuple as `content`; the
        // FIXED program runs and reads it via `(input)` — data, never code.
        let request = Request::new(Verb::Source, Iri::parse("urn:test:echo-prog").unwrap())
            .with_arg("content", ArgRef::Inline(b"a booking".to_vec()));
        let rep = block_on(kernel().issue(request, &lisp_cap())).unwrap();
        assert_eq!(String::from_utf8(rep.bytes).unwrap(), "got: a booking");
    }

    #[test]
    fn a_stored_program_requires_the_lisp_cap() {
        let request = Request::new(Verb::Source, Iri::parse("urn:test:echo-prog").unwrap())
            .with_arg("content", ArgRef::Inline(b"x".to_vec()));
        let err = block_on(kernel().issue(request, &Capability::scoped(Vec::<String>::new())))
            .unwrap_err();
        assert!(matches!(err, Error::Denied(_)), "got: {err:?}");
    }

    #[test]
    fn eval_without_cap_is_denied_at_entry() {
        let err = try_eval(&Capability::scoped(Vec::<String>::new()), "(+ 1 2)").unwrap_err();
        // A permanent, typed capability denial — not a generic endpoint string.
        assert!(matches!(err, Error::Denied(_)));
        assert!(!err.is_transient());
    }

    #[test]
    fn denied_sink_is_caught_in_lisp_without_panic() {
        // The vault denies the write (the eval cap lacks `urn:cap:test:write`); the
        // typed `Denied` surfaces as a catchable Steel error, trapped by
        // `with-handler` — so the program recovers and returns a value, no panic.
        assert_eq!(
            eval_ok(
                &lisp_cap(),
                r#"(with-handler (lambda (err) "caught") (sink "urn:test:vault" "data"))"#,
            ),
            "caught"
        );
    }

    #[test]
    fn piped_content_fills_the_source_input() {
        // Pipeline citizenship: a value piped into `urn:lisp:eval` arrives as
        // `content` and is read as the s-expression when `in` is absent.
        let request = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
            .with_arg("content", ArgRef::Inline(b"(+ 40 2)".to_vec()));
        let rep = block_on(kernel().issue(request, &lisp_cap())).unwrap();
        assert_eq!(String::from_utf8(rep.bytes).unwrap(), "42");
    }

    // ---- supporting behavior ---------------------------------------------

    #[test]
    fn an_uncaught_denial_surfaces_as_an_error_not_a_panic() {
        // Without `with-handler`, the denied sink propagates out of the eval as a
        // Rust `Err` — proving the denial is a real (catchable) error, never a panic.
        assert!(try_eval(&lisp_cap(), r#"(sink "urn:test:vault" "data")"#).is_err());
    }

    #[test]
    fn source_with_no_input_is_supported() {
        // The friendly `source` wrapper is variadic: one argument reads a resource
        // with no input (here a constant), proving `(source iri)` as well as
        // `(source iri input)`.
        assert_eq!(eval_ok(&lisp_cap(), r#"(source "urn:test:ping")"#), "pong");
    }

    #[test]
    fn explicit_steel_dialect_is_accepted() {
        let request = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
            .with_arg("in", ArgRef::Inline(b"(* 6 7)".to_vec()))
            .with_arg("dialect", ArgRef::Inline(b"steel".to_vec()));
        let rep = block_on(kernel().issue(request, &lisp_cap())).unwrap();
        assert_eq!(String::from_utf8(rep.bytes).unwrap(), "42");
    }

    #[test]
    fn an_unknown_dialect_is_rejected() {
        let request = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
            .with_arg("in", ArgRef::Inline(b"(+ 1 2)".to_vec()))
            .with_arg("dialect", ArgRef::Inline(b"elisp".to_vec()));
        let err = block_on(kernel().issue(request, &lisp_cap())).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }));
    }

    // ---- describe: the ArgSpec contract -----------------------------------

    #[test]
    fn describe_declares_the_argspec_and_required_capability() {
        let d = eval().describe();
        assert!(d.verbs.contains(&Verb::Source));
        assert!(d.verbs.contains(&Verb::Meta));
        assert_eq!(d.requires, vec![CAP_LISP.to_string()]);

        // `in` is the sole REQUIRED input — so the engine routes a piped/positional
        // value to it (pipeline citizenship) — typed xsd:string.
        let in_arg = d.inputs.iter().find(|a| a.name == "in").expect("`in`");
        assert!(in_arg.required);
        assert_eq!(in_arg.class.as_deref(), Some(XSD_STRING));
        let required: Vec<&str> = d
            .inputs
            .iter()
            .filter(|a| a.required)
            .map(|a| a.name.as_str())
            .collect();
        assert_eq!(required, vec!["in"], "exactly one required input");

        // `dialect` is an optional enum defaulting to steel.
        let dialect = d
            .inputs
            .iter()
            .find(|a| a.name == "dialect")
            .expect("`dialect`");
        assert!(!dialect.required);
        assert_eq!(dialect.one_of, vec![DIALECT_STEEL]);
        assert_eq!(dialect.default.as_deref(), Some(DIALECT_STEEL));

        // The Source action synthesized from the flat description carries the cap.
        let source = d
            .action_specs()
            .into_iter()
            .find(|a| a.verb == Verb::Source)
            .expect("Source action");
        assert_eq!(source.requires, vec![CAP_LISP.to_string()]);
    }

    // ---- amortized-engine isolation & stdlib ------------------------------

    /// Assert that a bare identifier does NOT resolve to `forbidden` in a fresh
    /// eval — i.e. a prior eval's `(define …)` did not leak. An unbound reference
    /// is correct isolation whether Steel renders it as void (empty string) or
    /// raises a free-identifier error; only the *leaked value* would be a bug.
    fn assert_unbound(cap: &Capability, ident: &str, forbidden: &str) {
        // An `Err` (free-identifier error) is also correct isolation; only an `Ok`
        // rendering the forbidden value would be a leak.
        if let Ok(rep) = try_eval(cap, ident) {
            assert_ne!(
                String::from_utf8(rep.bytes).unwrap(),
                forbidden,
                "`{ident}` leaked the value from a previous eval"
            );
        }
    }

    #[test]
    fn a_define_does_not_leak_into_the_next_eval() {
        // The crux of the pool: each eval runs on an engine built for it alone, so a
        // global defined in one eval is invisible to the next. If a single shared
        // engine (or a leaky rollback) were used, eval 2 would see 5.
        let cap = lisp_cap();
        assert_eq!(eval_ok(&cap, "(define leaked 5) leaked"), "5");
        // A second eval that references `leaked` must NOT get 5.
        assert_unbound(&cap, "leaked", "5");
        // And the prelude's verbs are on every engine.
        assert_eq!(eval_ok(&cap, r#"(source "urn:test:ping")"#), "pong");
    }

    #[test]
    fn stdlib_higher_order_functions_work() {
        // `map` and `lambda` are on the sandbox's allowlist, beside the prelude.
        assert_eq!(
            eval_ok(&lisp_cap(), "(map (lambda (x) (* x x)) (list 1 2 3))"),
            "(1 4 9)"
        );
    }

    #[test]
    fn many_sequential_evals_reuse_the_pool_correctly() {
        // Exercise pooled-worker reuse: repeated evals through the same warm worker
        // must each be correct and isolated (no accumulated state).
        let cap = lisp_cap();
        for i in 0..25 {
            assert_eq!(
                eval_ok(&cap, &format!("(define n {i}) (* n 2)")),
                format!("{}", i * 2)
            );
        }
        // After 25 defines of `n`, a bare `n` is still unbound (never leaked the
        // last value, 24).
        assert_unbound(&cap, "n", "24");
    }

    // ---- cacheability: opt-in, mutation-safe, never fresher than inputs ----

    /// A capability that also grants `urn:cap:test:write`, so the vault sink
    /// *succeeds* (exercising an ALLOWED mutation, not just a denied one).
    fn writing_cap() -> Capability {
        Capability::scoped(["urn:cap:lisp", "urn:cap:test:write"])
    }

    /// A fixed clock, so a `cacheable/ttl` deadline is deterministic.
    struct FixedClock(u64);
    impl ikigai_core::Clock for FixedClock {
        fn now(&self) -> ikigai_core::Time {
            ikigai_core::Time::from_millis(self.0)
        }
    }

    #[test]
    fn no_opt_in_stays_uncacheable() {
        // Rule 3 (default): without `(cacheable …)`, the result keeps the safe
        // `Always` default — a plain eval may mutate.
        let rep = try_eval(&lisp_cap(), "(+ 1 2)").unwrap();
        assert_eq!(rep.expiry, Expiry::Always);
    }

    #[test]
    fn opt_in_makes_a_pure_eval_permanently_cacheable() {
        // Rule: `(cacheable expr)` on a pure eval → `Never`.
        let rep = try_eval(&lisp_cap(), "(cacheable (+ 1 2))").unwrap();
        assert_eq!(rep.expiry, Expiry::Never);
        assert_eq!(String::from_utf8(rep.bytes).unwrap(), "3"); // still returns expr's value
    }

    #[test]
    fn a_cacheable_eval_is_served_from_the_cache_on_re_resolution() {
        // The opt-in genuinely participates in the kernel cache: a second identical
        // resolve of a `(cacheable …)` eval is a HIT (one kernel across both issues).
        let k = kernel();
        let cap = lisp_cap();
        let req = || {
            Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
                .with_arg("in", ArgRef::Inline(b"(cacheable (+ 1 2))".to_vec()))
        };
        assert!(!k.is_cached(&req(), &cap), "not cached before first issue");
        assert_eq!(
            String::from_utf8(block_on(k.issue(req(), &cap)).unwrap().bytes).unwrap(),
            "3"
        );
        assert!(
            k.is_cached(&req(), &cap),
            "a cacheable eval is cached after the first resolve"
        );
    }

    #[test]
    fn a_denied_mutation_forces_uncacheable_despite_opt_in() {
        // Rule (mutation wins): a Sink was issued — even though DENIED and caught —
        // so the opt-in is ignored and the result stays `Always`.
        let rep = try_eval(
            &lisp_cap(),
            r#"(cacheable (with-handler (lambda (e) "caught") (sink "urn:test:vault" "x")))"#,
        )
        .unwrap();
        assert_eq!(String::from_utf8(rep.bytes.clone()).unwrap(), "caught");
        assert_eq!(rep.expiry, Expiry::Always, "a mutation forbids caching");
    }

    #[test]
    fn an_allowed_mutation_forces_uncacheable_despite_opt_in() {
        // Rule (mutation wins), the stronger case: the sink SUCCEEDS (write grant),
        // a real side effect — the opt-in is still ignored, result `Always`.
        let rep = try_eval(&writing_cap(), r#"(cacheable (sink "urn:test:vault" "x"))"#).unwrap();
        assert_eq!(String::from_utf8(rep.bytes.clone()).unwrap(), "stored");
        assert_eq!(
            rep.expiry,
            Expiry::Always,
            "a successful write forbids caching"
        );
    }

    #[test]
    fn opt_in_over_a_pure_source_stays_never() {
        // A cacheable source under the opt-in → still `Never` (both permanent).
        let rep = try_eval(&lisp_cap(), r#"(cacheable (source "urn:test:pure"))"#).unwrap();
        assert_eq!(rep.expiry, Expiry::Never);
    }

    #[test]
    fn opt_in_over_a_volatile_source_inherits_its_volatility() {
        // Rule (never fresher than inputs): the SAME opt-in over a volatile source
        // (`Always`) is clamped by the kernel's dependency fold to `Always`, NOT the
        // `Never` the author asked for. Contrast with `opt_in_over_a_pure_source…`.
        let rep = try_eval(&lisp_cap(), r#"(cacheable (source "urn:test:volatile"))"#).unwrap();
        assert_eq!(
            rep.expiry,
            Expiry::Always,
            "a cacheable eval is no fresher than its most volatile input"
        );
    }

    #[test]
    fn ttl_opt_in_with_a_clock_yields_a_deadline() {
        // Rule: `(cacheable/ttl secs expr)` under a kernel WITH a clock → `At(now + secs)`.
        let space = ikigai_fn::space().bind(Exact::new("urn:lisp:eval"), eval());
        let k = Kernel::new(Arc::new(space)).with_clock(Arc::new(FixedClock(1_000)));
        let req = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap()).with_arg(
            "in",
            ArgRef::Inline(b"(cacheable/ttl 300 (+ 1 2))".to_vec()),
        );
        let rep = block_on(k.issue(req, &lisp_cap())).unwrap();
        // now = 1000 ms, +300 s = +300_000 ms → deadline 301_000.
        assert_eq!(
            rep.expiry,
            Expiry::At(ikigai_core::Time::from_millis(301_000))
        );
    }

    #[test]
    fn ttl_opt_in_is_cached_until_its_deadline() {
        use std::sync::atomic::{AtomicU64, Ordering};

        struct AdvancingClock(AtomicU64);
        impl ikigai_core::Clock for AdvancingClock {
            fn now(&self) -> ikigai_core::Time {
                ikigai_core::Time::from_millis(self.0.load(Ordering::SeqCst))
            }
        }

        let clock = Arc::new(AdvancingClock(AtomicU64::new(1_000)));
        let space = ikigai_fn::space().bind(Exact::new("urn:lisp:eval"), eval());
        let k = Kernel::new(Arc::new(space)).with_clock(clock.clone());
        let cap = lisp_cap();
        let req = || {
            Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap()).with_arg(
                "in",
                ArgRef::Inline(b"(cacheable/ttl 300 (+ 1 2))".to_vec()),
            )
        };

        assert!(!k.is_cached(&req(), &cap));
        assert_eq!(block_on(k.issue(req(), &cap)).unwrap().bytes, b"3");
        clock.0.store(300_999, Ordering::SeqCst);
        assert!(k.is_cached(&req(), &cap), "cached within the TTL");
        assert_eq!(block_on(k.issue(req(), &cap)).unwrap().bytes, b"3");
        clock.0.store(301_000, Ordering::SeqCst);
        assert!(!k.is_cached(&req(), &cap), "expired at the deadline");
    }

    #[test]
    fn ttl_opt_in_without_a_clock_declines_to_cache() {
        // Rule: a clockless kernel cannot evaluate a deadline, so a `cacheable/ttl`
        // opt-in falls back to `Always` rather than risk serving forever.
        let rep = try_eval(&lisp_cap(), "(cacheable/ttl 300 (+ 1 2))").unwrap();
        assert_eq!(rep.expiry, Expiry::Always);
    }

    #[test]
    fn cutting_a_sourced_thread_invalidates_the_cached_eval() {
        // Threads stay AUTOMATIC: the module never sets threads, yet the golden
        // thread declared by a sourced resource flows onto the cached eval via the
        // kernel's dependency union — so cutting it invalidates the eval that read it.
        let k = kernel();
        let cap = lisp_cap();
        let req = || {
            Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap()).with_arg(
                "in",
                ArgRef::Inline(b"(cacheable (source \"urn:test:threaded\"))".to_vec()),
            )
        };
        block_on(k.issue(req(), &cap)).unwrap();
        assert!(k.is_cached(&req(), &cap), "cached after first resolve");
        k.cut("urn:test:threaded");
        assert!(
            !k.is_cached(&req(), &cap),
            "cutting the sourced resource's thread invalidated the cached eval"
        );
    }

    // ---- the Steel → `Sexpr` adapter --------------------------------------
    //
    // The sexpr→SPARQL compiler itself is `ikigai-sexpr`'s, tested there (string
    // assertions, escaping/validation, malformed-input rejection). This crate now
    // owns only the Steel→`Sexpr` seam, tested here; the end-to-end `(sparql-select …)`
    // tests below prove the whole path (adapt → ikigai-sexpr compile → issue) unchanged.

    /// Read a Steel source form to the `SteelVal` the `(sparql-select …)` builtin
    /// receives — the exact quoted value the real reader produces. A bare Steel engine,
    /// NOT the kernel.
    fn read_val(src: &str) -> SteelVal {
        Engine::new()
            .run(src.to_string())
            .expect("test s-expr must read")
            .last()
            .expect("a value")
            .clone()
    }

    #[test]
    fn steelval_to_sexpr_maps_the_four_datum_kinds() {
        // A quoted list carrying a symbol, a string, and an integer maps element-wise
        // onto the neutral `Sexpr` datum (List/Symbol/Str/Int) — the whole adapter seam.
        let val = read_val(r#"'(select ?s "x" 5)"#);
        assert_eq!(
            steelval_to_sexpr(&val).unwrap(),
            Sexpr::List(vec![
                Sexpr::Symbol("select".to_string()),
                Sexpr::Symbol("?s".to_string()),
                Sexpr::Str("x".to_string()),
                Sexpr::Int(5),
            ])
        );
    }

    #[test]
    fn steelval_to_sexpr_rejects_an_unsupported_variant() {
        // A boolean has no home in the neutral datum: a clear, catchable error (mapped
        // to a Steel error at the builtin), never a panic.
        assert!(steelval_to_sexpr(&read_val("#t")).is_err());
    }

    // ---- end-to-end: `(sparql-select …)` through a real SPARQL engine -------

    /// A kernel that binds the real `ikigai-sparql` module (all four query verbs) plus
    /// the Lisp eval endpoint — so `(sparql-select …)` runs a compiled query end-to-end.
    fn sparql_kernel() -> Kernel {
        let space = ikigai_sparql::space().bind(Exact::new("urn:lisp:eval"), eval());
        Kernel::new(Arc::new(space))
    }

    /// Evaluate `src` against [`sparql_kernel`] and return the body text.
    fn sparql_eval_ok(src: &str) -> String {
        let request = Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
            .with_arg("in", ArgRef::Inline(src.as_bytes().to_vec()));
        String::from_utf8(
            block_on(sparql_kernel().issue(request, &lisp_cap()))
                .unwrap()
                .bytes,
        )
        .unwrap()
    }

    #[test]
    fn sparql_select_runs_a_compiled_query_end_to_end() {
        // The always-loaded ikigai vocabulary guarantees a non-empty solution set, so
        // `?s ?p ?o` with LIMIT 1 returns exactly one binding as sparql-results JSON.
        let out =
            sparql_eval_ok(r#"(sparql-select '(select (?s ?p ?o) (where (?s ?p ?o)) (limit 1)))"#);
        assert!(
            out.contains("\"bindings\""),
            "expected sparql-results JSON, got: {out}"
        );
        assert!(
            out.contains("\"value\""),
            "expected a non-empty solution set, got: {out}"
        );
    }

    #[test]
    fn a_quasiquote_composed_query_matches_the_literal() {
        // Homoiconic composition: splicing a var list (`,vars`) and patterns (`,@…`)
        // into a quasiquoted query yields the SAME result as writing it literally —
        // the query is built by composition, never string concatenation.
        let literal =
            sparql_eval_ok(r#"(sparql-select '(select (?s ?p ?o) (where (?s ?p ?o)) (limit 1)))"#);
        let composed = sparql_eval_ok(
            r#"(define vars '(?s ?p ?o))
               (define patterns (list '(?s ?p ?o)))
               (sparql-select `(select ,vars (where ,@patterns) (limit 1)))"#,
        );
        assert_eq!(composed, literal);
    }

    #[test]
    fn a_bad_query_sexpr_is_catchable_in_lisp() {
        // A compile error is a catchable Steel error (like a denied verb), trapped by
        // `with-handler` — the program recovers, no panic, no query issued.
        assert_eq!(
            sparql_eval_ok(r#"(with-handler (lambda (e) "caught") (sparql-select '(nonsense)))"#,),
            "caught"
        );
    }

    // ---- `(invoke …)` — the general named-argument verb ---------------------

    #[test]
    fn invoke_passes_a_named_argument_through_the_kernel() {
        // `(invoke 'source iri "in" v)` reaches a real sibling module's `in` argument
        // via the general path — the same result as the `(source iri v)` sugar, proving
        // named args flow through unchanged.
        assert_eq!(
            eval_ok(
                &lisp_cap(),
                r#"(invoke 'source "urn:iki:fn:toUpper" "in" "hi")"#
            ),
            "HI"
        );
    }

    #[test]
    fn invoke_accepts_symbol_argument_names() {
        // Names may be symbols (`'in`), coerced to their text — the lispy surface.
        assert_eq!(
            eval_ok(
                &lisp_cap(),
                r#"(invoke 'source "urn:iki:fn:toUpper" 'in "hi")"#
            ),
            "HI"
        );
    }

    #[test]
    fn invoke_carries_the_verb_so_a_sink_still_forbids_caching() {
        // The verb is carried through the general path, so a mutating `(invoke 'sink …)`
        // forces the eval uncacheable despite the `(cacheable …)` opt-in — exactly like
        // the `(sink …)` wrapper. (The write succeeds under the write grant.)
        let rep = try_eval(
            &writing_cap(),
            r#"(cacheable (invoke 'sink "urn:test:vault" "content" "x"))"#,
        )
        .unwrap();
        assert_eq!(String::from_utf8(rep.bytes.clone()).unwrap(), "stored");
        assert_eq!(
            rep.expiry,
            Expiry::Always,
            "a mutation via invoke still forbids caching"
        );
    }

    #[test]
    fn invoke_with_a_dangling_name_is_catchable() {
        // An odd number of trailing terms (a name with no value) is a clear, catchable
        // error — trapped by `with-handler`, never a panic, no sub-request issued.
        assert_eq!(
            eval_ok(
                &lisp_cap(),
                r#"(with-handler (lambda (e) "caught") (invoke 'source "urn:iki:fn:toUpper" "in"))"#,
            ),
            "caught"
        );
    }

    #[test]
    fn invoke_with_an_unknown_verb_is_catchable() {
        // An unrecognized verb name is a catchable error, not a panic.
        assert_eq!(
            eval_ok(
                &lisp_cap(),
                r#"(with-handler (lambda (e) "caught") (invoke 'frobnicate "urn:iki:fn:toUpper" "in" "hi"))"#,
            ),
            "caught"
        );
    }

    // ---- `(graph …)` — homoiconic Turtle authoring --------------------------

    #[test]
    fn graph_compiles_a_sexpr_to_turtle() {
        // `(graph '(graph …))` compiles the graph-shaped s-expr to canonical Turtle
        // in-process — a pure transform (no verb issued), so any kernel serves it.
        let out = eval_ok(
            &lisp_cap(),
            r#"(graph '(graph
                 (prefix (ex "http://example.org/") (foaf "http://xmlns.com/foaf/0.1/"))
                 (ex:alice a foaf:Person)
                 (ex:alice foaf:name "Alice")))"#,
        );
        assert!(
            out.contains("@prefix ex: <http://example.org/> ."),
            "expected the ex: prefix line, got: {out}"
        );
        assert!(
            out.contains("ex:alice foaf:name \"Alice\" ."),
            "expected the name triple, got: {out}"
        );
        // Turtle spells the type triple either way, and ikigai-sexpr 0.5.1 began writing
        // the `a` shorthand: the test pins the triple, not the spelling.
        assert!(
            out.contains("ex:alice rdf:type foaf:Person .")
                || out.contains("ex:alice a foaf:Person ."),
            "expected the type triple, got: {out}"
        );
    }

    #[test]
    fn graph_composes_with_quasiquote() {
        // Homoiconic composition: splicing triples (`,@…`) into a quasiquoted graph
        // yields the SAME Turtle as writing them literally — built by composition,
        // never string concatenation.
        let prefixes = r#"(prefix (ex "http://example.org/") (foaf "http://xmlns.com/foaf/0.1/"))"#;
        let literal = eval_ok(
            &lisp_cap(),
            &format!(
                r#"(graph '(graph {prefixes} (ex:alice a foaf:Person) (ex:bob a foaf:Person)))"#
            ),
        );
        let composed = eval_ok(
            &lisp_cap(),
            &format!(
                r#"(define triples (list '(ex:alice a foaf:Person) '(ex:bob a foaf:Person)))
                   (graph `(graph {prefixes} ,@triples))"#
            ),
        );
        assert_eq!(composed, literal);
    }

    #[test]
    fn a_bad_graph_sexpr_is_catchable_in_lisp() {
        // A graph compile error (wrong head) is a catchable Steel error, trapped by
        // `with-handler` — the program recovers, no panic.
        assert_eq!(
            eval_ok(
                &lisp_cap(),
                r#"(with-handler (lambda (e) "caught") (graph '(notgraph (ex:a ex:b ex:c))))"#,
            ),
            "caught"
        );
    }
    /// A Steel VM panic must reach the caller as an ERROR with a cause, not as
    /// "evaluator thread panicked".
    ///
    /// The case that matters: calling a function defined in an EARLIER evaluation. When
    /// evals were clones of one warm template, they shared a compiler that knew the
    /// symbol while the fresh clone had no slot for it, which surfaced as `index out of
    /// bounds` and told a REPL user nothing about what they did. An engine per eval
    /// makes it a plain free identifier; the explanation must still be attached.
    #[test]
    fn a_definition_from_an_earlier_eval_reports_isolation_not_a_panic() {
        let kernel = Kernel::new(Arc::new(
            EndpointSpace::new().bind(Exact::new("urn:lisp:eval"), eval()),
        ));
        let run = |src: &str| {
            block_on(
                kernel.issue(
                    Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap())
                        .with_arg("content", ArgRef::Inline(src.as_bytes().to_vec())),
                    &Capability::root(),
                ),
            )
        };
        // Define in one evaluation...
        run("(define (foo x) x)").expect("the define itself is fine");
        // ...and call it in the next.
        let err = run("(foo 42)").expect_err("not in scope");
        let text = err.to_string();
        assert!(
            text.contains("each evaluation is isolated"),
            "must explain the isolation, got: {text}"
        );
        assert!(
            !text.contains("thread panicked"),
            "must not leak the panic wording: {text}"
        );
    }

    /// The other half of the same mistake: a name no evaluation ever defined gets
    /// the same explanation, so the guidance never depends on what ran before.
    #[test]
    fn an_identifier_never_defined_also_explains_the_isolation() {
        let kernel = Kernel::new(Arc::new(
            EndpointSpace::new().bind(Exact::new("urn:lisp:eval"), eval()),
        ));
        let err = block_on(kernel.issue(
            Request::new(Verb::Source, Iri::parse("urn:lisp:eval").unwrap()).with_arg(
                "content",
                ArgRef::Inline(b"(quokka-never-defined 1)".to_vec()),
            ),
            &Capability::root(),
        ))
        .expect_err("not in scope");
        let text = err.to_string();
        assert!(
            text.contains("each evaluation is isolated"),
            "must explain the isolation, got: {text}"
        );
    }
}
