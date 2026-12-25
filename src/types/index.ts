// 智谱 AI 限制项
export interface ZhipuLimitItem {
  type: string;           // TOKENS_LIMIT | TIME_LIMIT
  unit: number;           // 3=五小时, 5=月, 6=周
  unitLabel: string;      // 中文标签
  number: number;         // 限制数量
  percentage: number;     // 已使用百分比 (0-100)
  nextResetTime: number | null;  // 重置时间戳（毫秒），周期未开始时为 null
  usage?: number;         // TIME_LIMIT 时的总量
  currentValue?: number; // TIME_LIMIT 时的当前值
  remaining?: number;     // TIME_LIMIT 时的剩余
  usageDetails?: { modelCode: string; usage: number }[];
}

// 智谱 AI 额度数据
export interface ZhipuQuotaData {
  limits: ZhipuLimitItem[];
  level: string;
}

// DeepSeek 余额信息
export interface DeepSeekBalanceInfo {
  currency: string;
  total_balance: string;
  granted_balance: string;
  topped_up_balance: string;
}

// DeepSeek 余额响应
export interface DeepSeekBalanceData {
  balance_infos: DeepSeekBalanceInfo[];
}

// DeepSeek 用量数据
export interface DeepSeekUsageData {
  balance: DeepSeekBalanceData | null;
}

// 火山引擎账户余额（来自 OpenAPI QueryBalanceAcct）
export interface VolcengineBalanceData {
  availableBalance: number;
  cashBalance: number;
  creditLimit: number;
  freezeAmount: number;
  arrearsBalance: number;
}

// 阿里云账户余额（来自 BSS OpenAPI QueryAccountBalance）
export interface AliyunBalanceData {
  availableAmount: number;
  availableCashAmount: number;
  creditAmount: number;
  mybankCreditAmount: number;
  currency: string;
}

// Claude Code 订阅用量窗口（来自 /api/oauth/usage）
export interface ClaudeCodeUsageWindow {
  utilization: number;       // 已使用百分比 (0-100)
  resets_at: string | null;  // ISO8601 时间戳
}

// Claude Code 额外（按量付费）用量
export interface ClaudeCodeExtraUsage {
  is_enabled: boolean;
  monthly_limit: number | null;
  used_credits: number | null;
  utilization: number | null;
  currency: string | null;
}

// Claude Code 本地日志用量统计（窗口起点与官方限额窗口对齐）
export interface ClaudeLocalUsage {
  fiveHourTokens: number;
  sevenDayTokens: number;
  sevenDayFableTokens: number;
}

// Claude Code 用量数据
export interface ClaudeCodeUsageData {
  fiveHour: ClaudeCodeUsageWindow | null;
  sevenDay: ClaudeCodeUsageWindow | null;
  sevenDayOpus: ClaudeCodeUsageWindow | null;
  sevenDaySonnet: ClaudeCodeUsageWindow | null;
  sevenDayFable: ClaudeCodeUsageWindow | null;
  extraUsage: ClaudeCodeExtraUsage | null;
  viaProxy: boolean;
  proxyUrl?: string;
  localUsage?: ClaudeLocalUsage | null;
}

// 磁盘使用量数据
export interface DiskUsageData {
  mountPoint: string;
  totalBytes: number;
  usedBytes: number;
  availableBytes: number;
  percentage: number;
}

// ---- 内存占用进程树（移植自 memory-watcher）----

export type MemoryPressure = 'normal' | 'warn' | 'critical';

export interface SystemMemory {
  totalBytes: number;
  usedBytes: number;
  swapUsedBytes: number;
  /** 当前交换文件总量（macOS 按需增减，会动态变化） */
  swapTotalBytes: number;
  pressure: MemoryPressure;
}

export interface ProcNode {
  pid: number;
  ppid: number;
  /** 进程自身内存 */
  footprintBytes: number;
  /** 子树内存总和（含自身，基于全量数据） */
  subtreeBytes: number;
  name: string;
  label: string | null;
  extraHints: string[];
  projectName: string | null;
  cwd: string | null;
  cmdline: string;
  ports: number[];
  /** 启动时刻，unix 毫秒 */
  startedAt: number;
  /** true = 内存 top N 本尊；false = 仅作为祖先被拉进树里 */
  isHot: boolean;
  /** 浏览器扩展上报的该 renderer 进程所服务的 tab 标题（无映射时为 null） */
  tabTitle: string | null;
  /** true = 该进程是某个已连接扩展的浏览器主进程（支持「休眠所有 Tab」） */
  isConnectedBrowser: boolean;
  children: ProcNode[];
}

export interface Snapshot {
  roots: ProcNode[];
  memory: SystemMemory;
  procCount: number;
  capturedAt: number;
  elapsedMs: number;
}

// 应用设置
export interface AppSettings {
  zhipuApiKey: string;
  deepseekApiKey: string;
  volcengineAccessKey: string;
  volcengineSecretKey: string;
  aliyunAccessKey: string;
  aliyunSecretKey: string;
  showClaudeCode: boolean;
  showZhipu: boolean;
  showDeepseek: boolean;
  showVolcengine: boolean;
  showAliyun: boolean;
  showDiskUsage: boolean;
  showMemory: boolean;
  /** 测试守护：限制 Claude Code 启动的 jest / gradle test 的 worker 数 */
  testGuardEnabled: boolean;
  refreshIntervalSec: number;
  proxyUrl: string;
  noProxyDns: string[];
}

// 余额历史支持的服务商
export type BalanceProvider = 'deepseek' | 'volcengine' | 'aliyun';

// 余额历史（每天一条，来自 Rust record_balance / get_balance_history）
export interface BalanceDay {
  day: string;              // YYYY-MM-DD
  balance: number;          // 当天最后一次成功余额
  recharge: number;         // 当天累计充值（已按 10 元向上取整）
  spend: number | null;     // 前一行余额 + 当天充值 - 当天余额
  sinceDay: string | null;  // 前一行日期；与 day 不相邻表示覆盖了断档区间
}

export type BalanceHistories = Record<BalanceProvider, BalanceDay[]>;

// 使用数据
export interface UsageData {
  zhipu: ZhipuQuotaData | null;
  deepseek: DeepSeekUsageData | null;
  volcengine: VolcengineBalanceData | null;
  aliyun: AliyunBalanceData | null;
  claudeCode: ClaudeCodeUsageData | null;
  diskUsage: DiskUsageData | null;
  histories: BalanceHistories;
  lastUpdated: string | null;
  error: string | null;
  zhipuError: string | null;
  deepseekError: string | null;
  volcengineError: string | null;
  aliyunError: string | null;
  claudeCodeError: string | null;
  diskUsageError: string | null;
}

// 测试守护（来自 Rust get_test_guard_status）
export type TestTool = 'jest' | 'gradle';
export type GuardAction = 'notified' | 'stopped' | 'killed';

export interface GuardEvent {
  /** 同一次干预的多条事件共享 id */
  incidentId: number;
  /** unix 毫秒 */
  at: number;
  action: GuardAction;
  tool: TestTool;
  /** Claude Code 会话的工作目录 */
  sessionCwd: string | null;
  sessionPid: number;
  testPid: number;
  workers: number;
  /** 干预时其它测试正在用的 worker 总数 */
  otherWorkers: number;
  /** 是否要求推迟 5 分钟启动 */
  postponed: boolean;
  /** 消息送达的渠道，如「flagship 项目/成员」「cmux term_xxx」；送达失败时为 null */
  deliveredVia: string | null;
  detail: string | null;
}

export interface GuardStatus {
  /** 已通知、尚未结束的干预数 */
  active: number;
  /** 新的在前 */
  history: GuardEvent[];
}
