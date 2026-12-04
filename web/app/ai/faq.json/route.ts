import branding from "../../../branding.json";
import { landingFaq } from "../../../lib/landing-faq";

export const dynamic = "force-static";

// The homepage FAQ as JSON, from the same source as the page and its FAQPage schema.
export function GET() {
  return Response.json({
    name: `${branding.productName} FAQ`,
    url: `${branding.baseUrl}/#faq`,
    faqs: landingFaq.map(({ question, answer }) => ({ question, answer })),
  });
}
