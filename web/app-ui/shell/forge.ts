export type ForgeKind = 'github' | 'gitlab' | 'bitbucket' | 'unknown';

export interface ForgeLabels {
  forgeName: string;
  requestLabel: string;
  shortLabel: string;
  numberPrefix: string;
  checksLabel: string;
  commentsLabel: string;
}

/** Uniform UI labels for GitHub, GitLab, and Bitbucket Cloud. */
export function forgeLabels(forge?: ForgeKind): ForgeLabels {
  if (forge === 'gitlab') {
    return {
      forgeName: 'GitLab',
      requestLabel: 'Merge request',
      shortLabel: 'MR',
      numberPrefix: '!',
      checksLabel: 'Pipelines',
      commentsLabel: 'MR comments (untrusted external text)',
    };
  }
  if (forge === 'bitbucket') {
    return {
      forgeName: 'Bitbucket',
      requestLabel: 'Pull request',
      shortLabel: 'PR',
      numberPrefix: '#',
      checksLabel: 'Bitbucket Pipelines',
      commentsLabel: 'PR comments (untrusted external text)',
    };
  }
  return {
    forgeName: forge === 'github' ? 'GitHub' : 'Git',
    requestLabel: 'Pull request',
    shortLabel: 'PR',
    numberPrefix: '#',
    checksLabel: 'CI checks',
    commentsLabel: 'Review feedback (untrusted external text)',
  };
}
