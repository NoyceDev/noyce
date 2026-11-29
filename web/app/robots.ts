import { MetadataRoute } from "next";
import branding from "../branding.json";

// Public pages are open to search engines and to the crawlers behind AI answer engines, so the product can be
// found and cited correctly. The signed-in app, the sign-in page, the demo and the API are not for indexing.
export default function robots(): MetadataRoute.Robots {
  const disallow = ["/api/", "/_next/", "/console", "/auth", "/demo"];
  const assistants = ["GPTBot", "OAI-SearchBot", "ChatGPT-User", "PerplexityBot", "ClaudeBot", "Claude-User", "Claude-SearchBot", "Google-Extended", "Applebot-Extended", "CCBot"];
  return { rules: [
    { userAgent: "*", allow: "/", disallow },
    ...assistants.map(userAgent => ({ userAgent, allow: "/", disallow })),
  ], sitemap: `${branding.baseUrl}/sitemap.xml`, host: branding.baseUrl };
}
