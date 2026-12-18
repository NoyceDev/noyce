"use client";

// Where `noyce account login` sends the provider back (ADR 0068). The page only shows the code;
// it never exchanges or sends it. The code is useless without the verifier, which never leaves
// the machine being signed in.
import { useEffect, useState } from "react";
import { CopyCommand } from "../../components/CopyCommand";

export default function CliSignIn() {
  const [returned, setReturned] = useState<{ code: string; error: string } | null>(null);
  useEffect(() => {
    const query = new URLSearchParams(window.location.search);
    setReturned({ code: query.get("code") ?? "", error: query.get("error_description") ?? "" });
  }, []);
  const code = returned?.code;

  return (
    <div className="sp-auth-page pm-auth">
      <section className="sp-auth-panel">
        <header className="sp-auth-heading">
          <h1>{returned && !code ? "Sign-in did not finish" : "Finish signing in"}</h1>
          <p>
            {code
              ? "Paste this code into the terminal where you ran noyce account login. It works once, only for that sign-in."
              : returned && "Run noyce account login again in your terminal, then open the new link it prints."}
          </p>
        </header>
        {code && <CopyCommand command={code} label="code" />}
        {returned?.error && <div className="sp-auth-feedback sp-auth-error" role="alert">{returned.error}</div>}
        {code && <p className="pm-picker-note">Do not share this code. Noyce never asks for it anywhere but your own terminal.</p>}
      </section>
    </div>
  );
}
