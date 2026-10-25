// Graph-golden driver: runs the UNMODIFIED reference V3Graph* code on graphs read from stdin.
//
// Input line (TAB separated):   op  simp  N  edges
//   edges = "from>to>weight>cutable" joined by ';' (vertex indices 0..N-1, creation order)
//   op "heap" instead reads a pairing-heap script in the `edges` column:
//     "i:key" insert a new node, "r:idx" remove node idx, "k:idx:key" increase key of node idx
// Output line: the four input columns, then the result column.
//
// Result = graph state after the op: vertices in list order as
//   "idx:rank:color:fanout|top.weight.cutable,top.weight.cutable..." joined by ';'
// (fanout printed %.17g).  See gen.py for the op list; the Rust test (graph_golden.rs)
// runs the same ops on the Rust port and compares the strings exactly.

#include "V3Graph.h"
#include "V3GraphAlg.h"
#include "V3GraphStream.h"
#include "V3PairingHeap.h"

#include <iostream>
#include <sstream>
#include <unordered_map>
#include <vector>

static std::vector<std::string> split(const std::string& s, char sep) {
    std::vector<std::string> out;
    std::string cur;
    std::istringstream is{s};
    while (std::getline(is, cur, sep)) out.push_back(cur);
    return out;
}

struct Built {
    V3Graph g;
    std::vector<V3GraphVertex*> vs;
    std::unordered_map<const V3GraphVertex*, int> idx;
    Built(int n, const std::string& edges) {
        for (int i = 0; i < n; ++i) {
            vs.push_back(new V3GraphVertex{&g});
            idx[vs.back()] = i;
        }
        for (const std::string& e : split(edges, ';')) {
            const auto f = split(e, '>');
            new V3GraphEdge{&g, vs.at(std::stoi(f[0])), vs.at(std::stoi(f[1])), std::stoi(f[2]),
                            f[3] != "0"};
        }
    }
    std::string state() {
        std::string out;
        char buf[128];
        bool firstv = true;
        for (V3GraphVertex& v : g.vertices()) {
            if (!firstv) out += ';';
            firstv = false;
            snprintf(buf, sizeof buf, "%d:%u:%u:%.17g|", idx[&v], v.rank(), v.color(), v.fanout());
            out += buf;
            bool firste = true;
            for (V3GraphEdge& e : v.outEdges()) {
                if (!firste) out += ',';
                firste = false;
                snprintf(buf, sizeof buf, "%d.%d.%d", idx[e.top()], e.weight(), e.cutable() ? 1 : 0);
                out += buf;
            }
        }
        return out;
    }
    std::string order(const std::vector<const V3GraphVertex*>& o) {
        std::string out;
        for (const V3GraphVertex* v : o) out += std::to_string(idx[v]) + ",";
        return out;
    }
};

struct RankLess {
    bool operator()(const V3GraphVertex* a, const V3GraphVertex* b) const {
        return a->rank() < b->rank();
    }
};

struct HKey {
    uint64_t k = 0;
    bool operator<(const HKey& o) const { return k < o.k; }
    void increase(uint64_t v) { k = v; }
};
struct HNode : PairingHeap<HKey>::Node {
    int id = 0;
};

static std::string runHeap(const std::string& script) {
    PairingHeap<HKey> heap;
    std::vector<HNode*> nodes;
    std::string out;
    for (const std::string& op : split(script, ';')) {
        const auto f = split(op, ':');
        if (f[0] == "i") {
            HNode* n = new HNode;
            n->id = static_cast<int>(nodes.size());
            nodes.push_back(n);
            heap.insert(n, HKey{std::stoull(f[1])});
        } else if (f[0] == "r") {
            heap.remove(nodes.at(std::stoi(f[1])));
        } else {
            heap.increaseKey(nodes.at(std::stoi(f[1])), std::stoull(f[2]));
        }
        auto* m = static_cast<HNode*>(heap.max());
        out += m ? std::to_string(m->id) : std::string{"-"};
        if (m) {
            auto* s = static_cast<HNode*>(heap.secondMax());
            out += "/" + (s ? std::to_string(s->id) : std::string{"-"});
        }
        out += ",";
    }
    return out;
}

int main() {
    std::string line;
    while (std::getline(std::cin, line)) {
        const auto col = split(line, '\t');
        // split() drops a trailing empty field; edges may be empty
        const std::string& op = col[0];
        v3Global.opt.m_fAcycSimp = col[1] != "0";
        const int n = std::stoi(col[2]);
        const std::string edges = col.size() > 3 ? col[3] : "";
        std::string result;
        GoldenLog::text().clear();
        GoldenLog::errors() = 0;
        try {
        if (op == "heap") {
            result = runHeap(edges);
        } else {
            Built b{n, edges};
            V3Graph& g = b.g;
            if (op == "acyc") {
                g.acyclic(&V3GraphEdge::followAlwaysTrue);
                if (GoldenLog::errors()) {  // non-cutable loop: real flow stops here
                    std::string t = GoldenLog::text();
                    std::string esc;
                    for (char c : t) {
                        if (c == '\n') esc += "\\n";
                        else esc += c;
                    }
                    result = "ERR " + esc;
                } else {
                    result = b.state() + " || ";
                    g.order();
                    result += b.state();
                }
            } else if (op == "strong") {
                g.stronglyConnected(&V3GraphEdge::followAlwaysTrue);
                result = b.state();
            } else if (op == "weak") {
                const uint32_t nc = g.weaklyConnected(&V3GraphEdge::followAlwaysTrue);
                result = std::to_string(nc) + " " + b.state();
            } else if (op == "redmax") {
                g.removeRedundantEdgesMax(&V3GraphEdge::followAlwaysTrue);
                result = b.state();
            } else if (op == "redsum") {
                g.removeRedundantEdgesSum(&V3GraphEdge::followAlwaysTrue);
                result = b.state();
            } else if (op == "trans") {  // DAG input
                g.removeTransitiveEdges();
                result = b.state();
            } else if (op == "rank") {  // DAG input
                g.rank();
                result = b.state() + " || ";
                g.rankMin();
                result += b.state();
            } else if (op == "order") {  // DAG input
                g.order();
                result = b.state();
            } else if (op == "stream") {  // DAG input
                for (size_t i = 0; i < b.vs.size(); ++i) b.vs[i]->rank(i % 3);
                for (GraphWay::en way : {GraphWay::FORWARD, GraphWay::REVERSE}) {
                    GraphStream<RankLess> s{&g, GraphWay{way}};
                    std::vector<const V3GraphVertex*> o;
                    while (const V3GraphVertex* v = s.nextp()) o.push_back(v);
                    result += b.order(o) + " | ";
                }
                for (GraphWay::en way : {GraphWay::FORWARD, GraphWay::REVERSE}) {
                    GraphStreamUnordered s{&g, GraphWay{way}};
                    std::vector<const V3GraphVertex*> o;
                    while (const V3GraphVertex* v = s.nextp()) o.push_back(v);
                    result += b.order(o) + " | ";
                }
            } else if (op == "par") {  // DAG input
                const auto r = g.parallelismReport(
                    [&](const V3GraphVertex* v) -> uint64_t { return b.idx[v] + 1; });
                result = std::to_string(r.vertexCount()) + " " + std::to_string(r.edgeCount()) + " "
                         + std::to_string(r.totalGraphCost()) + " "
                         + std::to_string(r.criticalPathCost());
            } else {
                std::cerr << "unknown op " << op << std::endl;
                return 2;
            }
        }
        } catch (const GoldenFatal&) {
            result = "FATAL";
        }
        std::cout << op << '\t' << col[1] << '\t' << col[2] << '\t' << edges << '\t' << result
                  << '\n';
    }
    return 0;
}
