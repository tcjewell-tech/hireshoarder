import "./App.css";

const P0_TOTAL = 4;

function App() {
  return (
    <main className="shell">
      <header>
        <h1>HiResHoard — Workshop Ready</h1>
        <p className="muted">Starter kit is in place. No features built yet.</p>
      </header>

      <section className="panel" aria-labelledby="status-heading">
        <h2 id="status-heading">Status</h2>
        <p>
          P0 features built: <span className="num">0 / {P0_TOTAL}</span>
        </p>
      </section>

      <section className="panel" aria-labelledby="tokens-heading">
        <h2 id="tokens-heading">Token preview</h2>
        <div className="row">
          <button type="button" className="btn btn-primary">
            Primary
          </button>
          <button type="button" className="btn btn-secondary">
            Secondary
          </button>
          <button type="button" className="btn btn-ghost">
            Ghost
          </button>
        </div>
      </section>
    </main>
  );
}

export default App;
