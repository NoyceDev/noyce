import DocPage from "../../../components/DocPage";
import { pageMetadata } from "../../../lib/seo";

export const metadata = pageMetadata(
  "/docs/insights",
  "Agent Usage, API-Equivalent Spend and Plan Value | Noyce",
  "Read the Insights screen: tokens and spend at API prices, the activity heatmap, value per agent against your plan price, projects and live limits."
);

export default function Page() {
  return (
    <DocPage
      path="/docs/insights"
      updated="2026-12-26"
      published="2026-12-05"
      title="Insights: Usage, Spend and Plan Value"
      answer="Insights shows how much your agents did and what that work would have cost at API prices: total tokens, cache savings, a daily activity heatmap, a table per agent that compares the spend with your plan price, a table per project, and every agent's limits. Numbers that are estimates carry a ~."
    >
      <section>
        <h2>{"Where is it?"}</h2>
        <p>{"Select Insights in the sidebar. Choose the period at the top: Today, 7 days, 30 days or All time. Noyce remembers your choice; 30 days is the default. All time can take a few seconds."}</p>
      </section>
      <section>
        <h2>{"What does each part mean?"}</h2>
        <ul>
          <li>{"The summary sentence gives the tokens used, what they are worth at API prices, and what prompt caching saved."}</li>
          <li>{"Activity is a heatmap of tokens per day over 6 months or a Year, with active days and your current streak."}</li>
          <li>{"By agent lists Spend at API prices, Your plan (the monthly price you set, or Not set) and Value, such as 3.2x your plan."}</li>
          <li>{"Projects lists chats, tokens and estimated spend per project."}</li>
          <li>{"Limits lists each agent's limit windows with percent left, a meter, the reset time and an estimated run-out time."}</li>
        </ul>
      </section>
      <section>
        <h2>{"Does it count all my computers?"}</h2>
        <p>{"Yes, when they share your Jake and Remote is on. Tokens, cost, activity and projects are added up, and a day counts for your streak when you worked on any of them. Projects with the same name count as one. Choose a single computer at the top to see it alone."}</p>
        <p>{"A computer that is off counts with what it used until it was last seen, and the page says how long ago that was. Limits belong to your agent accounts, so they are not added up: you see the readings of the computer you are on. The computers ask each other directly over the encrypted Remote connection. The numbers are kept on your computers, not in your Noyce account. Plan value uses the plan prices set on the computer you are on."}</p>
      </section>
      <section>
        <h2>{"How do I set my plan price?"}</h2>
        <p>{"Open Settings > Advanced. Under Plans, type the monthly price for Claude plan, ChatGPT plan and Google AI plan. The plan price is monthly whatever period you view; Value compares API prices with the share of your plan for that period."}</p>
      </section>
      <section>
        <h2>{"Can I trust these numbers?"}</h2>
        <p>{"Spend is what the same tokens would cost at public API prices. It is not your subscription bill. Each turn is priced at what the model cost on the day it ran, from a public price list that Noyce downloads once a day (Settings > Advanced > Model prices). Every dollar amount is an estimate and carries a ~. When none of the usage in a period has a known price, Spend says Cost not known instead of a number; when only part of it does, the amount counts the priced part and carries a *, and pointing at it says how many turns are unpriced (the status bar shows today's spend the same way). In Limits, a reading that may be old says Last reading may be out of date. A reset that has passed shows Reset passed, waiting for a new reading, and a missing value shows Not reported rather than zero. The quota and cost guide explains where each number comes from."}</p>
      </section>
      <section>
        <h2>{"Why does an agent show no limits?"}</h2>
        <p>{"No reading yet means the agent has not reported a limit window. Run the agent once. For Claude Code, turn on Exact limits in Settings > Agents, or run noyce limits enable claude. The quota limits guide explains where each agent's limits come from."}</p>
      </section>
      <section>
        <h2>{"Export and refresh"}</h2>
        <p>{"Settings > Advanced > Export usage downloads every recorded usage row as noyce-usage.csv. If numbers look stale, select Re-read in the same place to read the agents' logs again. From a terminal, noyce report --range 7d prints the same kind of report."}</p>
      </section>
      <section>
        <h2>{"On the phone"}</h2>
        <p>{"On the desktop, Settings > Account > Publish usage to your account lets your phone show limits, spend and activity of that computer while it is off. It is off by default, and chat text is never sent."}</p>
      </section>
      <section>
        <h2>Related reading</h2>
        <p><a href="/docs/quota-and-cost">Quota and cost</a> · <a href="/docs/model-pricing">Model pricing</a> · <a href="/docs/quota-limits-explained">Quota limits explained</a> · <a href="/docs/cli-reference">CLI reference</a></p>
      </section>
    </DocPage>
  );
}
