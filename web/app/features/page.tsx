import { pageMetadata } from "../../lib/seo";
import FeaturesClient from "./FeaturesClient";

export const metadata = pageMetadata(
  "/features",
  "Features | Noyce",
  "Everything Noyce does: your coding agents side by side, switching when a limit runs out, your phone as a remote, code review, integrations and usage.",
);

export default function FeaturesPage() {
  return <FeaturesClient />;
}
