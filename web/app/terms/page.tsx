import DocPage from "../../components/DocPage";
import { pageMetadata } from "../../lib/seo";
import branding from "../../branding.json";

const SUPPORT_EMAIL = "support@noyce.dev";
const PRIVACY_EMAIL = "privacy@noyce.dev";

export const metadata = pageMetadata(
  "/terms",
  "Terms of Service — Noyce",
  "Terms for using Noyce: the Apache-2.0 software, the optional account, Remote and notification services, third-party agents, estimates and liability.",
);

export default function Page() {
  return (
    <DocPage
      path="/terms"
      updated="2026-12-16"
      title="Terms of Service"
      answer="Noyce is open-source software you run on your own computer to work with coding agents you installed yourself. These terms cover the software and the optional online services: the account, Remote, notifications, the sign-in service and problem reports. Noyce does not provide AI models, agent subscriptions or guaranteed results."
    >
      <section>
        <h2>Who these terms are with</h2>
        <p>
          These terms are between you and the Noyce developer, who makes Noyce and runs its online services. By
          using the software or the services you accept them. Questions go to{" "}
          <a href={`mailto:${SUPPORT_EMAIL}`}>{SUPPORT_EMAIL}</a>.
        </p>
      </section>

      <section>
        <h2>The software</h2>
        <p>
          The Noyce software is licensed under the <a href={`${branding.sourceRepository}/blob/main/LICENSE`}>Apache License 2.0</a>.
          You may use, change and redistribute it, including commercially, under that license. Third-party
          components keep their own licenses. Nothing in these terms limits the rights the license gives you.
        </p>
      </section>

      <section>
        <h2>The optional services</h2>
        <p>
          You need no account to use Noyce on your computer. The account, the Remote relay at relay.noyce.dev,
          notifications, the sign-in service that connects GitHub, GitLab, Bitbucket, Linear and Jira, and problem
          reports are offered at no charge, as they are, and may change, be limited or stop. You must be at least 16 to
          create an account. Keep your sign-in safe: anyone signed in to your account can reach your desktop through
          Remote. You can stop using the services at any time and ask for your account to be deleted, as described
          in the <a href="/privacy">privacy notice</a>.
        </p>
        <p>
          Accounts that abuse the services, for example by attacking the relay or other users, may be suspended
          or removed.
        </p>
      </section>

      <section>
        <h2>Acceptable use</h2>
        <ul>
          <li>Use Noyce lawfully, and only on computers, accounts and repositories you are allowed to use.</li>
          <li>Follow the terms, rate limits and access rules of your agent providers and connected services.</li>
          <li>Do not use Noyce to get around another system&apos;s security or to give an agent permissions you would not give it yourself.</li>
          <li>Do not overload, probe or misuse the relay, notification service, sign-in service, report service or account service.</li>
        </ul>
      </section>

      <section>
        <h2>Your agents and other services</h2>
        <p>
          Claude Code, Codex, Antigravity and other agents are separate products from Anthropic, OpenAI, Google and
          others. Their terms, charges and limits apply to your use of them. The same goes for GitHub, GitLab,
          Bitbucket, Jira, Linear, Slack and Discord when you connect them, including the Noyce GitHub App you install
          on your GitHub account, and to SSH machines you add. You are responsible for those accounts and machines, and
          for reviewing what an agent does before you merge, push or deploy it. When you allow an agent to write to a
          connected service without asking, or approve a write it asks for, that write is made with your account.
        </p>
      </section>

      <section>
        <h2>Your work</h2>
        <p>
          You keep all rights to your code, prompts, chats and other content. Noyce claims no ownership of them and
          does not use them for anything except running the features you use.
        </p>
      </section>

      <section>
        <h2>Names and logo</h2>
        <p>
          The Noyce name and logo are not covered by the software license. The{" "}
          <a href={`${branding.sourceRepository}/blob/main/TRADEMARKS.md`}>trademark policy</a> explains how you may use them.
        </p>
      </section>

      <section>
        <h2>Estimates</h2>
        <p>
          Costs, limits, plan value and savings that Noyce shows are estimates unless marked exact. They are not a
          bill. Check charges and limits with your provider.
        </p>
      </section>

      <section>
        <h2>No warranty</h2>
        <p>
          Noyce and its services are provided &ldquo;as is&rdquo;, without warranties of any kind, to the extent the
          law allows. They may contain errors, and the services may be unavailable at times.
        </p>
      </section>

      <section>
        <h2>Limitation of liability</h2>
        <p>
          To the extent the law allows, the Noyce developer is not liable for what agents do, for charges from your
          providers, for changes to your code, for lost data, or for indirect or consequential losses. Keep backups
          and review changes before you apply them. Nothing here limits liability that the law does not allow to be
          limited, or your rights as a consumer.
        </p>
      </section>

      <section>
        <h2>Law</h2>
        <p>
          These terms do not choose the law of a particular country. The consumer and other protections that the law
          where you live gives you still apply.
        </p>
      </section>

      <section>
        <h2>Changes</h2>
        <p>
          The date at the top shows when these terms last changed. Changes that affect the online services are listed
          in the <a href="/changelog">changelog</a> before they take effect. If you keep using the services after
          that, the new terms apply. Privacy requests go to{" "}
          <a href={`mailto:${PRIVACY_EMAIL}`}>{PRIVACY_EMAIL}</a>.
        </p>
      </section>
    </DocPage>
  );
}
