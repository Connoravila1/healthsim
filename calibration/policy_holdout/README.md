# Historical policy validation

HealthSim makes paired forecasts for Medicaid expansion, enhanced marketplace credits and the end of continuous Medicaid enrollment. The same simulated people, employers and providers experience both the historical policy and a comparison policy. The historical forecast is scored against changes in coverage in the Census survey and changes in uncompensated hospital costs per discharge in CMS filings. The comparison policy shows how much of the predicted change the model attributes to the lever. Only one policy path occurred in the real world.

| Independent evaluation | Geography | Result |
| --- | --- | --- |
| [First panel](panel/README.md) | Kentucky–Tennessee and West Virginia–Virginia | Two of eight within tolerance. Expansion beat zero differential change. |
| [Reserve panel](reserve/README.md) | Arkansas–Mississippi and Ohio–North Carolina | Two of eight within tolerance. Zero differential change performed better for all three reforms. |
| [Geographic confirmation](geography) | The remaining 40 states and DC, with 20 January expansion adopters relative to regional controls | Five of eight within tolerance. Expansion beat zero differential change. Enhanced credits and unwinding missed that benchmark. |

The primary score requires all eight error limits and a lower normalized error than zero differential change for each reform. Separate state estimates, preperiod trends, simulation seed variation and ACS sampling margins help interpret that score. Illinois and Missouri were development states. After a panel is opened it can be used to diagnose errors. Its original held-back score remains on record. [Protocol and freeze history](PROTOCOL.md) · [Development comparisons](development/README.md)

## What this measures

The forecasts condition on the economic path that actually occurred, including state unemployment, and on the dated policies in the scenarios. The initial state populations use prior Census vintages. National calibration, published evidence about these reforms and results from previously opened states informed model development. These are tests of the ability to transport a model to new state comparisons. The project also has a separate one-year forecast benchmark that varies the policy and economic information supplied at each December origin. [Annual forecast validation](../annual/validation.md)

Insurers can test designs, launch products and withdraw them as premiums, enrollment and costs change. At the frozen geographic revision the parameter registry labels all 13 insurer product-search settings as assumptions, including launch cost, entry probability and the profit horizon. It also labels seven of eight hospital charity settings as assumptions, including collection requirements and the share of expenses public hospitals allocate to charity. Those labels describe how the values were chosen. The eight historical tests measure observable coverage and hospital responses. They provide no direct test of the predicted market share for a new product such as bundled life and health insurance. [Insurer product search](../../crates/hs-coverage/src/search.rs) · [Product-search parameters](../../params/coverage/coverage_search.toml) · [Hospital charity parameters](../../params/delivery/globals.toml)
