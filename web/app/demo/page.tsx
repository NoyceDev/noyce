import type { Metadata } from "next";
import DemoUi from "../../components/DemoUi";

// The live demo shown on the landing page: the real app on made-up data.
export const metadata: Metadata = {
  title: "Gnomcode demo",
  robots: { index: false, follow: false },
};

export default function Page() {
  return <DemoUi />;
}
