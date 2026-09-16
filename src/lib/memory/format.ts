const KB = 1024;
const MB = KB * 1024;
const GB = MB * 1024;

/**
 * 内存数值格式化。用的是二进制单位（1024 进制，即 GiB/MiB/KiB 的量级，
 * 只是标签仍写 GB/MB/KB）。注意活动监视器自 10.6 起用的是十进制单位，
 * 同一个字节数在这里和活动监视器里显示的数字会有约 7% 的差异，不是 bug。
 */
export function formatBytes(bytes: number): string {
  if (bytes >= GB) return `${(bytes / GB).toFixed(1)} GB`;
  if (bytes >= MB) return `${Math.round(bytes / MB)} MB`;
  return `${Math.round(bytes / KB)} KB`;
}

/** 进程已运行时长。startedAt 为 0（取不到）时返回空串。 */
export function formatDuration(startedAt: number, now: number): string {
  if (startedAt <= 0) return '';

  const totalMinutes = Math.max(0, Math.floor((now - startedAt) / 60_000));
  const days = Math.floor(totalMinutes / (60 * 24));
  const hours = Math.floor((totalMinutes % (60 * 24)) / 60);
  const minutes = totalMinutes % 60;

  if (days > 0) return `${days}d ${hours}h`;
  if (hours > 0) return `${hours}h${minutes}m`;
  return `${minutes}m`;
}

/**
 * 路径缩略：home 目录换成 ~，超长时保留头尾、中段用 … 省略。
 * 尾段（通常是项目目录名）永远完整保留。
 */
export function shortenPath(path: string, maxLen = 48): string {
  const home = '/Users/';
  let out = path;

  if (path.startsWith(home)) {
    const rest = path.slice(home.length);
    const slash = rest.indexOf('/');
    out = slash === -1 ? '~' : `~${rest.slice(slash)}`;
  }

  if (out.length <= maxLen) return out;

  const segments = out.split('/');
  const last = segments[segments.length - 1];
  const head = segments[0];
  // 头 + '/…/' + 尾
  const shortened = `${head}/…/${last}`;
  return shortened.length <= maxLen ? shortened : `…/${last}`;
}
