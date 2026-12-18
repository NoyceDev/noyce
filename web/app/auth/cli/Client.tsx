"use client";

// Where `noyce account login` sends the provider back (ADR 0068). The page only shows the code;
// it never exchanges or sends it. The code is useless without the verifier, which never leaves
// the machine being signed in. Supabase codes are UUIDs; anything else in the link is not shown.
import { useEffect, useState } from "react";
import { CopyCommand } from "../../components/CopyCommand";

export default function CliSignIn() {
  const [returned, setReturned] = useState<{ code: string; error: boolean } | null>(null);
  useEffect(() => {
    const query = new URLSearchParams(window.location.search);
    const code = query.get("code") ?? "";
    setReturned({ code: /^[A-Za-z0-9_-]{1,512}$/.test(code) ? code : "", error: query.has("error") || query.has("error_description") });
  }, []);
  const code = returned?.code;

  return (
    <div className="sp-auth-page pm-auth">
      <section className="sp-auth-panel">
        <header className="sp-auth-heading">
          <h1>{returned && !code ? "Sign-in did not finish" : "Finish signing in"}</h1>
          <p>
            {code
              ? "Paste this code into the terminal where you ran noyce account login. It works once, only for that sign-in, and expires 5 minutes after you opened the link."
              : returned && "Run noyce account login again in your terminal, then open the new link it prints."}
          </p>
        </header>
        {code && <CopyCommand command={code} label="code" />}
        {returned?.error && <div className="sp-auth-feedback sp-auth-error" role="alert">GitHub or your account did not finish the sign-in, or it was cancelled.</div>}
        {code && <p className="pm-picker-note">Do not share this code. Noyce never asks for it anywhere but your own terminal. If you did not just run noyce account login yourself, close this page and do not give this code to anyone.</p>}
      </section>
    </div>
  );
}
