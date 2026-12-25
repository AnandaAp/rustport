# react-hook-lowering Specification

## Purpose

Define the behavioral contract for bounded structural lowering of React hooks (`useEffect`, `useMemo`, `useCallback`, `useContext`) in web targets (`dioxus`, `leptos`, `yew`) with explicit accounting in status and verification outputs.

## Requirements

### Requirement: useEffect Dependency Array and Cleanup Extraction

For web targets (`dioxus`, `leptos`, `yew`), the system MUST distinguish `[]` (mount-only), omitted dependency arrays (every-render with `TODO(rustport)` note), and simple identifier lists `[a, b]`, and MUST detect top-level `return () =>` / `return function` cleanup while tracking brace depth and skipping strings and comments, emitting a tagged cleanup skeleton comment when present.

#### Scenario: useEffect with identifier dependencies and cleanup lowers structurally
- **WHEN** a React component contains `useEffect(() => { subscribe(id); return () => unsubscribe(id); }, [id])`
- **THEN** the emitted web component wraps the effect in the target framework's reactive effect primitive referencing `id` and includes a tagged `// TODO(rustport): cleanup` skeleton comment

#### Scenario: useEffect with empty dependency array lowers as mount-only effect
- **WHEN** a React component contains `useEffect(() => { init(); }, [])`
- **THEN** the emitted web component lowers the hook as a mount-only effect without fabricating reactive dependencies

#### Scenario: useEffect with non-identifier dependency expression falls back safely
- **WHEN** a `useEffect` dependency array contains complex expressions or exceeds scan caps
- **THEN** the system records an `OpaqueSpan` or tagged `TODO(rustport)` comment without failing conversion or executing unbounded parsing

### Requirement: Tagged TODO Stubs for Memoization and Context Hooks

For `useMemo`, `useCallback`, and `useContext` calls in web targets, the system MUST emit tagged `TODO(rustport)` stubs that preserve the hook name and extracted identifier dependencies without attempting full JavaScript business-logic transpilation.

#### Scenario: useMemo emits tagged TODO(rustport) stub
- **WHEN** a React component contains `const total = useMemo(() => compute(items), [items])`
- **THEN** the emitted web component includes a `TODO(rustport)` stub naming `useMemo` and dependency `items`

#### Scenario: useContext emits tagged TODO(rustport) stub
- **WHEN** a React component contains `const theme = useContext(ThemeContext)`
- **THEN** the emitted web component includes a `TODO(rustport)` stub referencing `ThemeContext` for manual context wiring

### Requirement: Hook Stub Accounting in Status and Verify

The system MUST count emitted `TODO(rustport)` hook stubs by scanning emitted `.rs` files and expose those counts additively in `rustport status` and `rustport verify` reports across human, JSON, and MCP outputs under `schema_version: 1`.

#### Scenario: Status and verify report emitted hook stub counts
- **WHEN** a ported web project contains emitted `TODO(rustport)` hook stubs
- **THEN** `rustport status` and `rustport verify` report the exact stub count in their additive `schema_version: 1` outputs
