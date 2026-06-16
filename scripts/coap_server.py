import logging
import asyncio
import aiocoap.resource as resource
import aiocoap

# 配置日志输出
logging.basicConfig(level=logging.INFO)
logger = logging.getLogger("coap-server")
logger.setLevel(logging.INFO)

class TelemetryResource(resource.Resource):
    """
    接收来自终端的遥测数据的 CoAP 资源路径 (Path: /telemetry)
    """
    async def render_post(self, request):
        # 解码接收到的 Payload
        try:
            payload = request.payload.decode('utf-8')
        except UnicodeDecodeError:
            payload = request.payload.hex()

        print(f"\n=== [CoAP Server] 收到来自 {request.remote.hostinfo} 的 POST 请求 ===")
        print(f"数据包内容 (Payload): {payload}")
        print("=================================================================\n")

        # 返回 CoAP 2.04 Changed 状态码作为确认响应 (ACK)
        return aiocoap.Message(code=aiocoap.CHANGED, payload=b"Success")

import socket

def get_local_ip():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        # 尝试连接任意外部 IP 从而获取当前活动的网卡 IP (不需要真实连通)
        s.connect(('10.255.255.255', 1))
        ip = s.getsockname()[0]
    except Exception:
        ip = '127.0.0.1'
    finally:
        s.close()
    return ip

async def main():
    # 创建资源节点树并注册 /telemetry
    root = resource.Site()
    root.add_resource(['telemetry'], TelemetryResource())

    # 获取本机的局域网 IP
    local_ip = get_local_ip()
    print(f"正在启动 CoAP 服务器，监听端口 coap://{local_ip}:5683/telemetry ...")
    
    # 绑定至本机具体 IP
    await aiocoap.Context.create_server_context(root, bind=(local_ip, 5683))

    # 保持事件循环持续运行
    await asyncio.get_running_loop().create_future()

if __name__ == "__main__":
    try:
        asyncio.run(main())
    except KeyboardInterrupt:
        print("\nCoAP 服务器已关闭。")
