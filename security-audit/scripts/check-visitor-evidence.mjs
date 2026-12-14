import { readFileSync } from 'node:fs';

function summarize(result) {
  if (result === null || typeof result !== 'object' || Array.isArray(result)) {
    throw new Error('Expected a visitor evidence object.');
  }
  const {
    schema_version: version, environment, actor, fixtures, revision, test_ref: testRef,
    public_sample_visible: publicVisible, private_sample_visible: privateVisible,
    ...otherFields
  } = result;
  if (Object.keys(otherFields).length > 0) {
    throw new Error('Use only the documented evidence fields. Omit rows and credentials.');
  }
  if (version !== 1 || !['local', 'staging'].includes(environment) ||
      actor !== 'anonymous' || fixtures !== 'synthetic') {
    throw new Error('Expected version 1 anonymous evidence from local or staging synthetic tests.');
  }
  if (typeof revision !== 'string' || !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(revision) ||
      typeof testRef !== 'string' || !testRef.trim() || /[\x00-\x1f\x7f]/.test(testRef) ||
      typeof publicVisible !== 'boolean' || typeof privateVisible !== 'boolean') {
    throw new Error('Expected a full commit hash, a test reference, and two Boolean outcomes.');
  }

  let reportedOutcome = 'inconclusive_public_control_failed';
  if (privateVisible) {
    reportedOutcome = 'private_synthetic_sample_reported_visible';
  } else if (publicVisible) {
    reportedOutcome = 'private_synthetic_sample_reported_withheld';
  }

  return {
    schema_version: 1,
    evidence_type: 'supplied_test_result',
    environment,
    revision,
    test_ref: testRef,
    public_control_passed: publicVisible,
    reported_outcome: reportedOutcome,
  };
}

try {
  const [file, ...extra] = process.argv.slice(2);
  if (!file || extra.length > 0) {
    throw new Error('Usage: node scripts/check-visitor-evidence.mjs RESULT.json');
  }
  let result;
  try {
    result = JSON.parse(readFileSync(file, 'utf8'));
  } catch {
    throw new Error('Could not read a valid JSON result file.');
  }
  console.log(JSON.stringify(summarize(result), null, 2));
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
