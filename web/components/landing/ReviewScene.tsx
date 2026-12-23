"use client";

import { useRef } from "react";
import { Mark, SceneButton } from "./parts";
import { useScene } from "./useScene";

const Line = ({ n, kind, children }: { n: number; kind?: "add" | "cut" | "new"; children: string }) =>
  <p className={kind ? `is-${kind}` : undefined}><span>{n}</span><code>{children}</code></p>;

/** A comment on one line, and the line it turns into. */
export default function ReviewScene() {
  const root = useRef<HTMLDivElement>(null);
  const { beat, go, control } = useScene(root, [1800, 3400, 2200], 1);
  return <div className="nl-app nl-review" ref={root}>
    <div className="nl-file"><b>CheckoutForm.tsx</b><span>+13</span><em>-1</em></div>
    <div className="nl-code">
      <Line n={12}>{"const [address, setAddress] = useState(null);"}</Line>
      <Line n={13} kind="add">{"const saved = useSavedAddresses();"}</Line>
      <Line n={14} kind="add">{"// Offer saved addresses first."}</Line>
      {beat >= 3 ? <Line key="new" n={15} kind="new">{"if (saved.length > 1 && !address) {"}</Line> : <Line key="old" n={15} kind="add">{"if (saved.length && !address) {"}</Line>}
      {beat >= 1 ? <div className="nl-note">
        <p>Only show this when there&apos;s more than one saved address.</p>
        {beat === 1 ? <button type="button" onClick={() => go(2)}>Send to Codex</button>
          : <span><Mark id="codex" size={16} />{beat === 2 ? "Codex is fixing it" : "Fixed by Codex"}</span>}
      </div> : null}
      <Line n={16} kind="add">{"  return <AddressPicker addresses={saved} />;"}</Line>
      <Line n={17} kind="add">{"}"}</Line>
      <Line n={18}>{"return <AddressForm onSubmit={setAddress} />;"}</Line>
    </div>
    <SceneButton control={control} />
  </div>;
}
