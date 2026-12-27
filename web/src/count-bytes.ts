/** 知らせる間隔。届くたびに知らせると、速い回線でメッセージがたまる。 */
const REPORT_STEP = 0.01;

/** 届いた割合を、おおよそ 1% ごとに知らせる。最後まで読めたら 1 を知らせる。 */
export async function countBytes(
  body: ReadableStream<Uint8Array>,
  total: number,
  report: (ratio: number) => void,
): Promise<void> {
  const reader = body.getReader();
  let received = 0;
  let reported = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) {
      report(1);
      return;
    }
    received += value.byteLength;
    const ratio = Math.min(received / total, 1);
    if (ratio - reported >= REPORT_STEP) {
      reported = ratio;
      report(ratio);
    }
  }
}
