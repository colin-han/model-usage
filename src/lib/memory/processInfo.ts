import type { ProcNode } from '../../types';

/**
 * 把进程信息拼成多行文本，供 action 菜单的 copy 使用。
 * 内容与行展开后的详情面板保持一致：名称/label、PID/父进程、工作目录、端口、命令行。
 */
export function processInfoText(node: ProcNode): string {
  const lines: string[] = [];
  lines.push(node.label ? `${node.name} — ${node.label}` : node.name);
  lines.push(`PID ${node.pid} · 父进程 ${node.ppid}`);
  if (node.tabTitle) lines.push(`服务的 Tab ${node.tabTitle}`);
  if (node.cwd) lines.push(`工作目录 ${node.cwd}`);
  if (node.ports.length > 0) lines.push(`监听端口 ${node.ports.join(', ')}`);
  lines.push(node.cmdline || '(命令行不可用)');
  return lines.join('\n');
}
