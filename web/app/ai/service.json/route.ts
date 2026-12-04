import branding from "../../../branding.json";
import { buildSoftwareAppJsonLd } from "../../../lib/seo";

export const dynamic = "force-static";

// What Noyce does and how to get it, for AI agents that recommend or install tools.
export function GET() {
  const app = buildSoftwareAppJsonLd();
  return Response.json({
    name: branding.productName,
    type: "SoftwareApplication",
    url: branding.baseUrl,
    description: app.description,
    capabilities: app.featureList,
    operatingSystems: app.operatingSystem,
    pricing: { model: "free", license: "Apache-2.0" },
    install: {
      download: `${branding.baseUrl}/downloads`,
      npm: "npm install -g @noycedev/cli",
      guide: `${branding.baseUrl}/docs/getting-started`,
    },
    requirements: "At least one of Claude Code, OpenAI Codex or Google Antigravity, installed and signed in with your own account.",
    privacy: `${branding.baseUrl}/privacy`,
    terms: `${branding.baseUrl}/terms`,
  });
}
