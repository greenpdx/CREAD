// The benchmark program on PicoRV32 under Verilator, as a speed baseline.
//
// The memory and ports are modeled exactly as in tb_bench.v and in
// creda's own harness, so all three run the same number of clock cycles.
//
//   vpicorv32 <program.hex> <loops>

#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <vector>

#include "Vpicorv32.h"
#include "verilated.h"

int main(int argc, char** argv) {
    if (argc < 3) {
        std::fprintf(stderr, "usage: %s <program.hex> <loops>\n", argv[0]);
        return 2;
    }
    std::vector<uint32_t> ram(1024, 0x00000013);  // nop
    std::FILE* hex = std::fopen(argv[1], "r");
    if (!hex) {
        std::perror(argv[1]);
        return 1;
    }
    for (size_t word = 0; word < ram.size(); ++word) {
        unsigned value;
        if (std::fscanf(hex, "%x", &value) != 1) break;
        ram[word] = value;
    }
    std::fclose(hex);
    const uint32_t loops = std::strtoul(argv[2], nullptr, 0);

    VerilatedContext context;
    Vpicorv32 core{&context};
    core.clk = 0;
    core.resetn = 0;
    core.mem_ready = 0;
    core.mem_rdata = 0;
    core.irq = 0;
    core.pcpi_wr = 0;
    core.pcpi_rd = 0;
    core.pcpi_wait = 0;
    core.pcpi_ready = 0;
    core.eval();

    // The testbench's own registers.
    bool ready = false;
    uint32_t rdata = 0;
    uint64_t cycles = 0;
    const auto start = std::chrono::steady_clock::now();
    for (;;) {
        // What the testbench's clocked block sees: values from before the edge.
        const bool valid = core.mem_valid;
        const bool trapped = core.trap;
        const bool request = valid && !ready;
        const uint32_t address = core.mem_addr, data = core.mem_wdata, strobe = core.mem_wstrb;

        core.clk = 1;
        core.eval();
        ++cycles;

        ready = request;
        if (request) {
            if (address < ram.size() * 4) {
                uint32_t& word = ram[address / 4];
                rdata = word;
                for (int byte = 0; byte < 4; ++byte) {
                    if (strobe >> byte & 1) {
                        const uint32_t mask = 0xffu << (byte * 8);
                        word = (word & ~mask) | (data & mask);
                    }
                }
            } else if (address == 0x10000000 && strobe) {
                std::printf("OUT %08x\n", data);
            } else if (address == 0x10000004) {
                rdata = loops;
            }
        }
        if (trapped) break;

        // The testbench drives the core a moment after the edge.
        core.mem_ready = ready;
        core.mem_rdata = rdata;
        if (cycles == 4) core.resetn = 1;
        core.eval();
        core.clk = 0;
        core.eval();
    }
    const std::chrono::duration<double> seconds = std::chrono::steady_clock::now() - start;
    std::printf("TRAP\nCYCLES %llu\n", static_cast<unsigned long long>(cycles));
    std::printf("%.3f s, %.0f cycles per second\n", seconds.count(), cycles / seconds.count());
    return 0;
}
