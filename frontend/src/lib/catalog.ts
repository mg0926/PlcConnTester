import type { PlcTestConfig, VendorEntry } from './api';

type Path = Pick<PlcTestConfig, 'vendor' | 'series' | 'cpu' | 'module' | 'interface' | 'protocol'>;

// Missing descendants mean "first choice under this parent", never a sibling's choices.
export function selection(catalog: VendorEntry[], path: Partial<Path>) {
  const vendor = catalog.find(v => v.vendor === path.vendor);
  const series = path.series === undefined ? vendor?.series_list[0] :
    vendor?.series_list.find(s => s.series === path.series);
  const cpu = path.cpu === undefined ? series?.cpus[0] : series?.cpus.find(c => c.cpu === path.cpu);
  const module = path.module === undefined ? cpu?.modules[0] : cpu?.modules.find(m => m.module === path.module);
  const candidate = path.protocol === undefined ? module?.candidates[0] :
    module?.candidates.find(c => c.interface === path.interface && c.protocol === path.protocol);
  return { vendor, series, cpu, module, candidate };
}

export function isSerial(iface: string) {
  return iface === 'Serial' || iface === 'RS-232';
}

export function hasDriver(path: Pick<Path, 'protocol' | 'interface'>) {
  return path.interface === 'Ethernet' && path.protocol === 'Modbus TCP';
}

export function newSimulatorConfig(catalog: VendorEntry[]): PlcTestConfig {
  const simulator = catalog.find(v => v.vendor.startsWith('Simulator'));
  if (simulator) {
    for (const series of simulator.series_list) {
      for (const cpu of series.cpus) {
        for (const module of cpu.modules) {
          const candidate = module.candidates.find(hasDriver);
          if (candidate?.default_port) {
            return {
              schema_version: 2, name: '로컬 가상 PLC 테스트',
              vendor: simulator.vendor, series: series.series, cpu: cpu.cpu, module: module.module,
              interface: candidate.interface, protocol: candidate.protocol,
              host: '127.0.0.1', port: candidate.default_port,
              serial_port: 'COM1', baudrate: 9600, unit_id: 1, timeout_ms: 2000,
              read_function: 'holding_registers', address: 0, count: 5,
            };
          }
        }
      }
    }
  }
  throw new Error('카탈로그에 기본 포트가 지정된 Modbus TCP 시뮬레이터가 없습니다.');
}
