# Guia de uso do Serylane

Instale o Serylane, importe sua assinatura ou um YAML local, escolha um modo de proxy e aprenda a configurar o roteamento, atualizar e resolver problemas.

## Baixar e instalar
<!-- anchor: install -->

Obtenha a versão estável verificada no [site oficial](https://serylane.cmmuu.com/pt-br/#download) ou na [central de downloads](https://downloads.cmmuu.com/projects/serylane). Nós, assinaturas e contas de IA não estão incluídos.

- Windows: x64 para PCs Intel ou AMD de 64 bits; ARM64 para Windows em Arm.
- macOS: use Chip da Apple para a série M ou Intel para um Mac Intel. Abra o DMG, arraste o app para Aplicativos e use macOS 13 ou posterior.
- Linux: escolha o AppImage da sua arquitetura, torne-o executável e abra-o.

A partir da v0.7.51, novos usuários escolhem o idioma da interface antes de entrar no Serylane. O instalador do Windows disponível no site oferece a escolha durante a instalação. No macOS, no Linux e nas instalações via MSI, a escolha aparece na primeira abertura. O idioma compatível com o sistema vem pré-selecionado e também é possível seguir o idioma do sistema. As atualizações mantêm o idioma salvo.

## Primeiros passos
<!-- anchor: quick-start -->

1. Em Assinaturas, informe nome e URL da assinatura Mihomo ou Clash Meta, valide e adicione. Para YAML local, abra em Perfis, confira e ative.
2. Confirme que o perfil desejado está selecionado. Selecionar uma configuração não inicia o proxy.
3. Ligue o proxy do sistema na barra superior, abra um site conhecido e verifique em Conexões se a solicitação chegou ao núcleo e seguiu a regra esperada.

## Escolher um modo de proxy
<!-- anchor: proxy-modes -->

- **Proxy do sistema**: para aplicativos que leem a configuração do sistema. No Linux usa o gsettings do GNOME.
- **TUN**: para aplicativos que ignoram o proxy do sistema. No macOS use o instalador completo assinado e autenticado pela Apple; autorize o auxiliar em Itens de Início e Extensões se solicitado. No Windows é experimental e exige privilégios de administrador. Não está implementado no Linux.
- **Porta local**: configure `127.0.0.1` e a porta mista no aplicativo, via HTTP ou SOCKS5. Não use a porta de controle.

O auxiliar pronto não comprova que o tráfego entrou no túnel. Confira o modo e uma conexão real.

No macOS, o proxy do sistema não abre um túnel, mesmo com o auxiliar autorizado ou o roteamento por domínio ativado. Entrar ou sair do TUN substitui o núcleo; downloads e fluxos do modelo podem precisar se reconectar. Se o núcleo encerrar inesperadamente, o Serylane verifica as configurações e tenta recuperá-lo até três vezes. Selecione Parar para cancelar.

## Gerenciar assinaturas
<!-- anchor: subscriptions -->

Cada linha mostra o nome da assinatura, a quantidade de nós, o consumo e a franquia, o vencimento, a última atualização da configuração e as ações. Apenas a assinatura ativa fica destacada. Quando um perfil YAML local está ativo, nenhuma linha fica destacada. Um dado não informado pelo provedor não significa zero.

Atualize uma linha pelo ícone ou todas as assinaturas de uma vez. Abra ⋯ para ver detalhes, editar, consultar versões ou excluir; o botão direito também permite editar. Os detalhes incluem as colunas ocultas em janelas estreitas. O consumo e a configuração são atualizados separadamente. Em caso de falha, a última configuração utilizável é mantida. Após trocar a URL, atualize manualmente; se a importação falhar, confira o link de assinatura Mihomo / Clash Meta e a rota de download.

## Seleção manual ou proxy de IA
<!-- anchor: nodes -->

Os modos são mutuamente exclusivos. Selecione um nó de um grupo e meça a latência, ou use o proxy de IA com 1 a 10 nós qualificados. Um único nó não tem reserva. Aplique o nó e aguarde a confirmação ou restaure a seleção automática. A troca só afeta novas conexões.

A partir da v0.7.52, após cada triagem completa bem-sucedida, o modo automático usa o nó qualificado mais bem classificado para as novas conexões. As verificações de rotina mantêm uma saída saudável. A triagem não substitui um nó fixado manualmente. Se o nó deixar de atender aos critérios e o núcleo confirmar que está rejeitando novas conexões do grupo, o proxy de IA mostra um aviso de pausa. Escolha outro nó ou restaure a seleção automática. Se não houver nó qualificado, a página indicará que está aguardando.

## Ferramentas de IA, domínios e Codex
<!-- anchor: ai-tools -->

O roteamento por domínio vem desligado. Só afeta conexões que já entram no núcleo no modo Regras. Selecione ferramentas ou domínios e uma saída, salve o rascunho e então ative ou aplique. `example.com` é o domínio raiz; `*.example.com` corresponde apenas aos subdomínios. Consulte [Roteamento por domínio](https://serylane.cmmuu.com/pt-br/docs/routing).

No macOS ou Windows, uma CLI Codex compatível aceita `codex --enable respect_system_proxy` para ler o proxy do sistema apenas naquela execução. O comando não ativa PAC nem adiciona troca automática de rota. Veja a [documentação da OpenAI](https://learn.chatgpt.com/docs/enterprise/managed-configuration#use-the-system-proxy-for-native-client-requests) e confirme com uma solicitação real concluída.

## Verificar e instalar atualizações
<!-- anchor: updates -->

Em Configurações → Atualização, confira a versão e a origem efetiva. O aplicativo tenta GitHub direto, o acelerador do projeto, GitHub pelo proxy Serylane ativo e a central de downloads. Versão, arquitetura e assinatura são verificadas. Se um atualizador antigo falhar, substitua o aplicativo com o instalador oficial correspondente e preserve a configuração. [Verificação](https://serylane.cmmuu.com/pt-br/docs/verification).

## Solucionar problemas
<!-- anchor: troubleshooting -->

- Aplicativo não passa pelo proxy: confira se o proxy do sistema ou TUN está ativo e consulte Conexões.
- TUN no macOS aguarda autorização: verifique os itens de início. Pare o proxy antes de reassociar o auxiliar.
- Porta ocupada: abra os detalhes técnicos e espere o TUN liberar a porta antes de tentar de novo.
- HTTP 401 indica que o endpoint pode ser alcançado, não que a conta ou a resposta do modelo foi validada.

No relato inclua versão, sistema, arquitetura, modo, horário e erro sem dados confidenciais. Não envie URLs de assinatura nem chaves.
